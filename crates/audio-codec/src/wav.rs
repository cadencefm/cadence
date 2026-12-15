//! A sample as the bytes of a WAV file: 16-bit PCM, with what is stated of it.

use crate::pcm::{self, Audio};
use crate::{riff, stated};
use cadence_dsp::level::{quantize_pcm, PcmBits};
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_sound::sample::{SampleMetadata, Undecoded};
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

/// Why audio was not written as a WAV.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unwritten {
    /// The audio has no frames.
    Empty,
    /// The audio is at this sample rate, outside [`RATES`].
    Rate(u32),
    /// The audio has more frames than `most`, the most a WAV of [`MAX_SAMPLE_FILE_BYTES`]
    /// holds of audio with as many channels beside the most a sample may state.
    TooLong { most: usize },
}

/// Why a WAV was not restated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unrestated {
    /// The bytes are not a RIFF WAVE file.
    NotWave,
    /// The file is this many bytes long, or would be once restated, which is more than
    /// [`MAX_SAMPLE_FILE_BYTES`].
    TooLarge { bytes: u64 },
    /// The WAV does not decode to a sample, for this reason.
    Undecoded(Undecoded),
    /// Its audio is coded, and only decoding it says how many frames it holds. The tag is
    /// the one its first `fmt ` chunk names that coding by, the one it gives after the
    /// rest where it says it does, and 0 when it has no `fmt ` chunk.
    Coded(u16),
}

/// A WAV restated, and what it states.
#[derive(Clone, Debug, PartialEq)]
pub struct Restated {
    /// The bytes of the file.
    pub wave: Vec<u8>,
    /// What the file states of its sample, as [`crate::decode`] reads it.
    pub stated: SampleMetadata,
}

/// A sample as 16-bit PCM: what is not a number is silence, and what is past full scale,
/// however far and with no end, stops there. This is where level is held as sound leaves
/// for a file.
pub(crate) fn quantize_pcm_i16(sample: f32) -> i16 {
    quantize_pcm(sample, PcmBits::B16) as i16
}

/// The bytes of a WAV of some audio, 16 bits to a sample, stating this of it. A loop or
/// a slice past the end of the audio is kept to it, and what a WAV cannot hold exactly is
/// held as [`restate`] says.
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
    let too_long = Unwritten::TooLong {
        most: most / usize::from(channels),
    };
    let data = samples.ok_or(too_long)? * WRITTEN_SAMPLE_BYTES;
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

/// A WAV that states this of its sample, kept inside the sample, with everything else
/// in it as it was wherever that would not be read as the sample's; and what it states.
///
/// What the file states is worked out from its chunks, and how many frames its audio
/// holds from its `fmt ` and `data` chunks, as [`crate::decode`] reads them; its audio is
/// not decoded. A file that states this already is given back as it is, byte for byte.
///
/// Otherwise the chunks that state what is changed are written anew, each in its place,
/// and every other chunk as it was, but that a chunk cut off before its end is closed
/// at the bytes it has, and the file's header gives the length it then has. A chunk the
/// file has none of follows the file's chunks, when it says anything, and whatever
/// follows them stays at the end. What is stated is written as [`encode`] writes it, and
/// the sample's `smpl` and `inst` keep what they hold besides; the cue points and loops
/// of the file's that stay keep their bytes. A slice keeps the identity of its cue point
/// unless another cue point the file holds has it, and a slice or a loop that is new is
/// given one that nothing in the file has: no cue point, no loop and nothing a note is
/// about.
///
/// The file restated reads back as stating this, except where a WAV cannot hold it, and
/// what is given back as what it states is what the file restated reads back as:
/// - a tuning with no key is held by `inst` alone, in whole cents;
/// - a pitch below the lowest key is held by `inst` alone, in whole cents, as `smpl`
///   gives none below its key;
/// - any other tuning is held as finely as `smpl` holds it, a 4,294,967,296th of a
///   semitone, which is the tuning itself unless it is within a quarter of a cent of its
///   key;
/// - keys that are every key, and velocities that are every velocity, read back as none.
///
/// What else the file holds is dropped only where keeping it would make the file read
/// back as stating something else, and a slice taken out goes with its cue point:
/// - the cue point a slice taken out was read from;
/// - a cue point of the file's that would be read inside the audio and would be read as a
///   slice, or give its label to a slice that has none;
/// - what is noted of an identity that only cue points that go have;
/// - every `labl` of a slice's cue point under the identity it keeps from the file,
///   whether or not the slice has a label to be written in its place;
/// - with no loop stated, the sample's loop, and each loop after it in the sample's
///   `smpl` that would then be read as the sample's;
/// - a `smpl` or an `inst` that says anything, when the sample's of its kind says nothing
///   once restated, as it would be read as the sample's;
/// - the sample's `smpl` or `inst` when, restated, it says nothing and holds nothing that
///   a new one would not.
///
/// Refused when the bytes are not a WAV that decodes to a sample, when its audio is coded
/// so that only decoding it says how long it is, or when the file, or the file restated,
/// would be longer than [`MAX_SAMPLE_FILE_BYTES`].
pub fn restate(wave: &[u8], stated: &SampleMetadata) -> Result<Restated, Unrestated> {
    restated(wave, stated, MAX_SAMPLE_FILE_BYTES as usize)
}

/// A WAV restated as [`restate`] restates it, where a file is at most `most` bytes long.
fn restated(wave: &[u8], stated: &SampleMetadata, most: usize) -> Result<Restated, Unrestated> {
    let chunks = riff::wave(wave).ok_or(Unrestated::NotWave)?;
    if wave.len() > most {
        let bytes = wave.len() as u64;
        return Err(Unrestated::TooLarge { bytes });
    }
    let audio = pcm::audio(chunks.clone(), MOST_SAMPLES).map_err(Unrestated::Undecoded)?;
    let (frames, rate) = match audio {
        Audio::Plain(plain) => (plain.frames(), plain.rate()),
        Audio::Ogg { tag, .. } | Audio::Coded(tag) => return Err(Unrestated::Coded(tag)),
    };
    let stated = stated::held(frames, rate, &stated.clone().within(frames));
    let was = stated::read(chunks.clone()).within(frames);
    if was == stated {
        return Ok(Restated {
            wave: wave.to_vec(),
            stated: was,
        });
    }
    let pieces = stated::restate(chunks, frames, rate, &stated);
    // Its chunks are those kept of a file of no more than `most` bytes and those made of
    // what a sample states, so 64 bits hold their length with the header's.
    let bytes = riff::HEADER as u64 + pieces.len() as u64;
    let length = usize::try_from(bytes).ok().filter(|length| *length <= most);
    let length = length.ok_or(Unrestated::TooLarge { bytes })?;
    let mut restated = riff::begin_wave(length);
    pieces.write_into(wave, &mut restated);
    let read = riff::wave(&restated).map(stated::read).unwrap_or_default();
    Ok(Restated {
        stated: read.within(frames),
        wave: restated,
    })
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
    use cadence_sound::sample::{Loop, SampleSlice, SliceLabel, Tuning, MAX_SLICE_LABEL_CHARS};

    #[test]
    fn a_sample_written_is_read_back_with_what_was_stated_of_it() {
        let audio = stereo(1_024);
        let stated = SampleMetadata {
            tuning: Tuning::nearest(MidiNote::new(36), 12.5),
            keys: KeyRange::only(36),
            velocities: MidiVelocities::new(10, 120),
            looped: Loop::new(SampleLoopMode::Forward, 120, 820),
            slices: [(0, "Kick"), (256, "Snare"), (512, ""), (768, "Open Hat")]
                .map(|(frame, label)| slice(frame, label))
                .into_iter()
                .collect(),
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
            tuning: Tuning::nearest(MidiNote::new(60), -25.0),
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
            let restated = restate(&plain, &most).map(|restated| restated.wave.len());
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
        let mono = Err(Unwritten::TooLong { most: 100 });
        assert_eq!(written(&tone(101), &nothing, 100), mono);
        assert!(written(&stereo(50), &nothing, 100).is_ok());
        let stereo_most = Err(Unwritten::TooLong { most: 50 });
        assert_eq!(written(&stereo(51), &nothing, 100), stereo_most);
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
        let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2.5, -3.0, 0.5]
            .to_vec()
            .into_boxed_slice();
        let odd = SampleFrames::new(48_000, odd, None).unwrap();
        let read = decode(encode(&odd, &nothing).unwrap(), None).unwrap();
        let full = 32_767.0 / 32_768.0;
        let half = 16_384.0 / 32_768.0;
        assert_eq!(read.audio().left(), [0.0, full, -full, full, -full, half]);
    }

    #[test]
    fn whatever_a_decoded_sample_holds_leaves_for_a_file_finite_through_any_gain() {
        // A float file holding the most 32 bits hold, what has no end and what is no
        // number is read as levels that are numbers, the most at the most.
        let held = [
            f32::MAX,
            -f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            0.25,
        ];
        let read = decode(crate::fixture::float_wave(48_000, 1, &held), None).unwrap();
        let most = f32::MAX;
        assert_eq!(read.audio().left(), [most, -most, most, -most, 0.0, 0.25]);
        // Through a gain above one the most a float holds has no end, which leaves for a
        // file at full scale; what is no number leaves as silence.
        let full = 32_767.0 / 32_768.0;
        for gain in [1.0, 2.0, 1.0e3, f32::MAX] {
            let heard: Vec<f32> = read.audio().left().iter().map(|l| l * gain).collect();
            let heard = SampleFrames::new(48_000, heard.into_boxed_slice(), None).unwrap();
            let written = encode(&heard, &SampleMetadata::default()).unwrap();
            let left = decode(written, None).unwrap().audio().left().to_vec();
            assert!(
                left.iter().all(|level| level.is_finite()),
                "{gain}: {left:?}"
            );
            assert_eq!(&left[..5], [full, -full, full, -full, 0.0], "{gain}");
        }
    }

    #[test]
    fn wav_encode_matches_the_exhaustive_16_bit_level_table() {
        let table = cadence_testkit::pcm_i16_levels();
        let levels: Box<[f32]> = table.iter().map(|&(level, _)| level).collect();
        let audio = SampleFrames::new(48_000, levels, None).unwrap();
        let wave = encode(&audio, &SampleMetadata::default()).unwrap();
        let data = riff::wave(&wave)
            .unwrap()
            .find(|chunk| chunk.id == *b"data")
            .unwrap()
            .body;
        let (chunks, remainder) = data.as_chunks::<WRITTEN_SAMPLE_BYTES>();
        assert!(remainder.is_empty());
        assert_eq!(chunks.len(), table.len());
        for (index, (&bytes, &(level, expected))) in chunks.iter().zip(&table).enumerate() {
            let got = i16::from_le_bytes(bytes);
            assert_eq!(
                got,
                expected,
                "index {index} level={level:?} (0x{:08x})",
                level.to_bits()
            );
        }
    }
}
