//! The audio of a WAV held as plain numbers, a frame of every channel after another:
//! whole numbers of 8, 16, 24 or 32 bits, or floats of 32 or 64. How its audio is held is
//! what the file's first `fmt ` chunk says, and how many frames it holds is read from its
//! first `data` chunk, without reading the audio, so a restate measures a WAV as a
//! decode does. A WAV whose audio is held any other way is coded, and only decoding it
//! says how long it is.

use crate::decode::{held_with, kept, said_channels};
use crate::riff::{le_u16, le_u32, Chunks};
use crate::wav::RATES;
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_sound::sample::Undecoded;
use std::ops::Range;

/// The tags a `fmt ` chunk gives for Ogg Vorbis.
const OGG: [u16; 3] = [0x674f, 0x6750, 0x6771];

/// The tag of a format whose real tag follows in the chunk.
const EXTENSIBLE: u16 = 0xFFFE;

/// The bytes of a `fmt ` chunk that says how plain numbers are laid out, and of one that
/// gives its real tag after them.
const FORMAT: usize = 16;
const FORMAT_EXTENSIBLE: usize = 40;

/// How a WAV holds its audio.
pub(crate) enum Audio<'a> {
    /// As plain numbers.
    Plain(Plain<'a>),
    /// As Ogg Vorbis, under this tag, in this part of the file's bytes.
    Ogg { tag: u16, data: Range<usize> },
    /// Coded some other way, under this tag, or under none when there is no `fmt ` chunk.
    Coded(u16),
}

/// A level as a sample holds it, by the one range rule: one past what 32 bits hold is
/// the most they hold of its sign, and what is no number is silence.
pub(crate) fn held_level(level: f64) -> f32 {
    let most = f64::from(f32::MAX);
    sanitize_clamp(level, -most, most, 0.0) as f32
}

/// How each number is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Number {
    /// A byte, from 0 to 255, silence at 128.
    Unsigned,
    /// A whole number of this many bytes, little-endian, silence at 0.
    Signed(usize),
    Float,
    Double,
}

impl Number {
    fn bytes(self) -> usize {
        match self {
            Self::Unsigned => 1,
            Self::Signed(bytes) => bytes,
            Self::Float => 4,
            Self::Double => 8,
        }
    }

    /// A number at its level, where full scale is 1, held as [`held_level`] holds it.
    fn level(self, bytes: &[u8]) -> f32 {
        let word = |bytes: &[u8]| {
            let mut word = [0; 8];
            word.get_mut(..bytes.len())
                .into_iter()
                .for_each(|start| start.copy_from_slice(bytes));
            word
        };
        let word = word(bytes.get(..self.bytes()).unwrap_or_default());
        match self {
            Self::Unsigned => (f32::from(word[0]) - 128.0) / 128.0,
            Self::Signed(bytes) => {
                // Shifted to the top of 64 bits, so that the sign is the number's.
                let shift = 64 - 8 * bytes as u32;
                let number = i64::from_le_bytes(word) << shift >> shift;
                (number as f64 / (1_u64 << (8 * bytes - 1)) as f64) as f32
            }
            Self::Float => {
                let [a, b, c, d, ..] = word;
                held_level(f64::from(f32::from_le_bytes([a, b, c, d])))
            }
            Self::Double => held_level(f64::from_le_bytes(word)),
        }
    }
}

/// A WAV's audio as plain numbers.
pub(crate) struct Plain<'a> {
    number: Number,
    channels: usize,
    rate: u32,
    /// The whole frames of its `data` chunk.
    data: &'a [u8],
}

impl Plain<'_> {
    pub fn frames(&self) -> usize {
        self.data.len() / (self.number.bytes() * self.channels)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The audio: its first channel, and its second when it has more than one.
    pub fn read(&self) -> Result<SampleFrames, Undecoded> {
        let width = self.number.bytes();
        let frames = self.data.chunks_exact(width * self.channels);
        let channel = |at: usize| -> Box<[f32]> {
            let sample = |frame: &[u8]| self.number.level(frame.get(at..).unwrap_or_default());
            frames.clone().map(sample).collect()
        };
        let right = (self.channels > 1).then(|| channel(width));
        SampleFrames::new(self.rate, channel(0), right).ok_or(Undecoded::Uneven)
    }
}

/// How a WAV's chunks hold its audio, as its first `fmt ` chunk says, and when that is
/// plain numbers, how many frames there are of it, which is no more than `most` samples
/// counting the channels a sample keeps. Refused where decoding it would be: when a
/// `fmt ` chunk says it has too many channels or too few, and of plain numbers, when they
/// are at a rate no sample is at, are more than `most`, are no frame at all, or are in no
/// `data` chunk.
pub(crate) fn audio<'a>(chunks: Chunks<'a>, most: usize) -> Result<Audio<'a>, Undecoded> {
    let formats = chunks.clone().filter(|chunk| &chunk.id == b"fmt ");
    said_channels(formats.clone().map(|format| le_u16(format.body, 2)))?;
    let format = formats.map(|format| format.body).next();
    let data = chunks.clone().find(|chunk| &chunk.id == b"data");
    let tag = format.and_then(tag).unwrap_or(0);
    if OGG.contains(&tag) {
        let data = data.ok_or(Undecoded::NoAudio)?;
        let data = data.at..data.at + data.body.len();
        return Ok(Audio::Ogg { tag, data });
    }
    let Some((number, channels, rate)) = format.and_then(plain) else {
        return Ok(Audio::Coded(tag));
    };
    if !RATES.contains(&rate) {
        return Err(Undecoded::Rate(rate));
    }
    let data = data.ok_or(Undecoded::NoAudio)?.body;
    let frame = number.bytes() * channels;
    let frames = data.len() / frame;
    held_with(0, frames, kept(channels), most)?;
    if frames == 0 {
        return Err(Undecoded::NoFrames);
    }
    Ok(Audio::Plain(Plain {
        number,
        channels,
        rate,
        data: data.get(..frames * frame).unwrap_or_default(),
    }))
}

/// The tag a `fmt ` chunk names how its audio is held by: the one it gives after the
/// rest when it says that it does, and otherwise its first.
fn tag(format: &[u8]) -> Option<u16> {
    match le_u16(format, 0)? {
        EXTENSIBLE if format.len() >= FORMAT_EXTENSIBLE => le_u16(format, 24),
        tag => Some(tag),
    }
}

/// How a `fmt ` chunk lays out plain numbers: how each is held, how many channels there
/// are and at what rate. None when it lays out anything else, or says it oddly.
fn plain(format: &[u8]) -> Option<(Number, usize, u32)> {
    if format.len() < FORMAT {
        return None;
    }
    let tag = tag(format)?;
    let channels = usize::from(le_u16(format, 2)?);
    let rate = le_u32(format, 4)?;
    let (block, bits) = (usize::from(le_u16(format, 12)?), le_u16(format, 14)?);
    let number = match (tag, bits) {
        (1, 8) => Number::Unsigned,
        (1, 16 | 24 | 32) => Number::Signed(usize::from(bits / 8)),
        (3, 32) => Number::Float,
        (3, 64) => Number::Double,
        _ => return None,
    };
    (channels > 0 && block == number.bytes() * channels).then_some((number, channels, rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::fixture::{format, wave_of};
    use crate::riff;

    /// A WAV of a format chunk and these bytes of audio.
    fn plain_wave(format: &[u8], data: &[u8]) -> Vec<u8> {
        wave_of(&[(b"fmt ", format), (b"data", data)])
    }

    /// What a WAV's audio is measured as: its frames when they are plain, or what it is.
    fn measured(wave: &[u8], most: usize) -> Result<Option<usize>, Undecoded> {
        let audio = audio(riff::wave(wave).unwrap(), most)?;
        Ok(match audio {
            Audio::Plain(plain) => Some(plain.frames()),
            Audio::Ogg { .. } | Audio::Coded(_) => None,
        })
    }

    #[test]
    fn plain_numbers_of_every_width_are_read_at_their_level() {
        let read = |format: &[u8], data: &[u8]| {
            let sample = decode(plain_wave(format, data), None).unwrap();
            (
                sample.audio().left().to_vec(),
                sample.audio().right().map(<[f32]>::to_vec),
            )
        };
        let bytes = [0x00, 0x80, 0xFF, 0x40];
        assert_eq!(
            read(&format(1, 1, 48_000, 8), &bytes).0,
            [-1.0, 0.0, 127.0 / 128.0, -0.5]
        );
        let half = (1_i32 << 22).to_le_bytes();
        let data = [&half[..3], &[0, 0, 0x80], &[0xFF, 0xFF, 0x7F]].concat();
        let full = 8_388_607.0 / 8_388_608.0;
        assert_eq!(read(&format(1, 1, 48_000, 24), &data).0, [0.5, -1.0, full]);
        let data = [i32::MIN, 1 << 29].map(i32::to_le_bytes).concat();
        assert_eq!(read(&format(1, 1, 48_000, 32), &data).0, [-1.0, 0.25]);
        let data = [2.5_f64, f64::NAN, -0.125, 1e300]
            .map(f64::to_le_bytes)
            .concat();
        let (left, right) = read(&format(3, 2, 48_000, 64), &data);
        assert_eq!(
            (left, right),
            (vec![2.5, -0.125], Some(vec![0.0, f32::MAX]))
        );

        // A format that gives its tag after the rest.
        let mut extensible = format(EXTENSIBLE, 1, 48_000, 16);
        extensible.extend_from_slice(&22_u16.to_le_bytes());
        extensible.extend_from_slice(&[16, 0, 0, 0, 0, 0]);
        extensible.extend_from_slice(&1_u16.to_le_bytes());
        extensible.extend_from_slice(&[0; 14]);
        let data = [16_384_i16, -32_768].map(i16::to_le_bytes).concat();
        assert_eq!(read(&extensible, &data).0, [0.5, -1.0]);
    }

    #[test]
    fn a_wav_holds_as_many_frames_as_its_data_holds_whole() {
        let stereo = format(1, 2, 48_000, 16);
        assert_eq!(
            measured(&plain_wave(&stereo, &[0; 4 * 10 + 3]), 100),
            Ok(Some(10))
        );
        // A chunk cut off at the end of the file holds what there is of it.
        let mut cut = plain_wave(&stereo, &[0; 4 * 10]);
        cut.truncate(cut.len() - 6);
        assert_eq!(measured(&cut, 100), Ok(Some(8)));
        assert_eq!(decode(cut, None).unwrap().frames(), 8);
        assert_eq!(
            measured(&plain_wave(&stereo, &[0; 3]), 100),
            Err(Undecoded::NoFrames)
        );
        let none = wave_of(&[(b"fmt ", &stereo)]);
        assert_eq!(measured(&none, 100), Err(Undecoded::NoAudio));
    }

    #[test]
    fn no_more_plain_audio_is_read_than_a_sample_may_hold() {
        // Of six channels, the two a sample keeps count.
        let six = plain_wave(&format(1, 6, 48_000, 16), &[0; 12 * 100]);
        assert_eq!(measured(&six, 200), Ok(Some(100)));
        assert_eq!(measured(&six, 199), Err(Undecoded::TooLong));
        let mono = plain_wave(&format(1, 1, 48_000, 8), &[0; 100]);
        assert_eq!(measured(&mono, 100), Ok(Some(100)));
        assert_eq!(measured(&mono, 99), Err(Undecoded::TooLong));
    }

    #[test]
    fn audio_held_any_other_way_is_coded() {
        let coded = |format: &[u8]| measured(&plain_wave(format, &[0; 64]), 100);
        // A-law, twelve bits, a block that is not a frame, and a chunk too short to say.
        assert_eq!(coded(&format(6, 1, 48_000, 8)), Ok(None));
        assert_eq!(coded(&format(1, 1, 48_000, 12)), Ok(None));
        let mut odd = format(1, 2, 48_000, 16);
        odd[12..14].copy_from_slice(&3_u16.to_le_bytes());
        assert_eq!(coded(&odd), Ok(None));
        assert_eq!(coded(&format(1, 1, 48_000, 16)[..14]), Ok(None));
        let silent = wave_of(&[(b"data", &[0; 8])]);
        assert!(matches!(
            audio(riff::wave(&silent).unwrap(), 100),
            Ok(Audio::Coded(0))
        ));
        // Ogg Vorbis, by its tag.
        let ogg = plain_wave(&format(0x674f, 1, 48_000, 16), b"OggS....");
        assert!(matches!(
            audio(riff::wave(&ogg).unwrap(), 100),
            Ok(Audio::Ogg { tag: 0x674f, .. })
        ));
    }

    #[test]
    fn how_audio_is_held_is_what_its_format_says() {
        // Plain numbers that begin as an Ogg stream does are plain numbers.
        let begun = plain_wave(&format(1, 1, 48_000, 16), b"OggS....");
        assert_eq!(measured(&begun, 100), Ok(Some(4)));
        // A format that gives its tag after the rest is coded under that tag, and under
        // its own when it is too short to give one.
        let mut extensible = format(EXTENSIBLE, 1, 8_000, 8);
        extensible.extend_from_slice(&22_u16.to_le_bytes());
        extensible.extend_from_slice(&[8, 0, 0, 0, 0, 0]);
        extensible.extend_from_slice(&6_u16.to_le_bytes());
        extensible.extend_from_slice(&[0; 14]);
        let tag =
            |format: &[u8]| match audio(riff::wave(&plain_wave(format, &[0; 8])).unwrap(), 100) {
                Ok(Audio::Coded(tag)) => Some(tag),
                _ => None,
            };
        assert_eq!(tag(&extensible), Some(6));
        assert_eq!(tag(&extensible[..30]), Some(EXTENSIBLE));
    }

    #[test]
    fn a_float_past_what_32_bits_hold_is_the_most_they_hold_and_no_number_is_silence() {
        let read = |data: &[u8], bits: u16| {
            let sample = decode(plain_wave(&format(3, 1, 48_000, bits), data), None).unwrap();
            sample.audio().left().to_vec()
        };
        let doubles = [
            1e39,
            -1e39,
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        let data = doubles.map(f64::to_le_bytes).concat();
        let most = f32::MAX;
        assert_eq!(read(&data, 64), [most, -most, most, most, -most, 0.0]);
        let floats = [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -0.5];
        let data = floats.map(f32::to_le_bytes).concat();
        assert_eq!(read(&data, 32), [most, -most, 0.0, -0.5]);
    }
}
