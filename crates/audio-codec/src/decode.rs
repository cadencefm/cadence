//! A sample decoded from the bytes of its file: WAV (PCM, floats, or Ogg Vorbis in its
//! data chunk), WavPack, FLAC, Ogg Vorbis, MP3 and AIFF.

use crate::riff::{self, le_u32, Chunks};
use crate::stated;
use crate::wav::RATES;
use cadence_dsp::math::sanitize_sample;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_sound::sample::{SampleData, SampleMetadata};
use std::fmt;
use std::io::Cursor;
use symphonia::core::{
    codecs::{audio::AudioDecoderOptions, CodecParameters},
    errors::Error as StreamError,
    formats::{probe::Hint, FormatOptions, TrackType},
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
};

/// The most samples a file may decode to, over all its channels.
const MOST_SAMPLES: usize = MOST_DECODED_BYTES / size_of::<f32>();
const MOST_DECODED_BYTES: usize = 128 * 1024 * 1024;

/// Why a file was not decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undecoded {
    /// It is empty.
    Empty,
    /// It is not a kind of audio file that is read.
    Unrecognised(Cause),
    /// It holds no audio to decode.
    NoAudio,
    /// Its audio is in a form that is not decoded.
    Unsupported(Cause),
    /// Its audio could not be read through.
    Corrupt(Cause),
    /// It ends before the first block of its audio does.
    Truncated,
    /// Its audio changes sample rate or channels part-way.
    Uneven,
    /// It decodes to more audio than a sample may hold.
    TooLong,
    /// It is at a sample rate outside [`RATES`].
    Rate(u32),
    /// It decodes to no frames.
    NoFrames,
}

/// What the decoder underneath said of the bytes it could not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cause(Box<str>);

impl Cause {
    fn of(said: impl fmt::Display) -> Self {
        Self(said.to_string().into_boxed_str())
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for Cause {}

impl fmt::Display for Undecoded {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(out, "the file is empty"),
            Self::Unrecognised(_) => write!(out, "the file is not audio of a kind that is read"),
            Self::NoAudio => write!(out, "the file holds no audio to decode"),
            Self::Unsupported(_) => {
                write!(out, "the file's audio is in a form that is not decoded")
            }
            Self::Corrupt(_) => write!(out, "the file's audio could not be read through"),
            Self::Truncated => write!(out, "the file ends before the first block of its audio"),
            Self::Uneven => write!(out, "the file changes sample rate or channels part-way"),
            Self::TooLong => {
                let most = MOST_DECODED_BYTES / (1024 * 1024);
                write!(out, "the file decodes to more than {most} MiB of audio")
            }
            Self::Rate(rate) => {
                let (low, high) = (RATES.start(), RATES.end());
                write!(
                    out,
                    "a sample rate of {rate} Hz is outside {low} to {high} Hz"
                )
            }
            Self::NoFrames => write!(out, "the file decodes to no audio"),
        }
    }
}

impl std::error::Error for Undecoded {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unrecognised(cause) | Self::Unsupported(cause) | Self::Corrupt(cause) => {
                Some(cause)
            }
            _ => None,
        }
    }
}

/// The sample that the bytes of a file decode to, with what the file states of it.
/// `extension` is the file's, for a kind of file that is not known by how it begins.
pub fn decode(bytes: Vec<u8>, extension: Option<&str>) -> Result<SampleData, Undecoded> {
    if bytes.is_empty() {
        return Err(Undecoded::Empty);
    }
    let (audio, stated) = if bytes.len() >= wavicle::block::HEADER_LEN && bytes.starts_with(b"wvpk")
    {
        wavpack(&bytes)?
    } else if let Some(stated) = riff::wave(&bytes).map(stated::read) {
        (wave(bytes)?, stated)
    } else {
        let extension = extension.map(str::to_ascii_lowercase);
        let audio = stream(bytes, extension.as_deref(), MOST_SAMPLES)?;
        (audio, SampleMetadata::default())
    };
    if !RATES.contains(&audio.sample_rate()) {
        return Err(Undecoded::Rate(audio.sample_rate()));
    }
    SampleData::new(audio, stated).ok_or(Undecoded::NoFrames)
}

/// A sample as a voice reads it: no sample that is no number, none past full scale.
fn kept(sample: f32) -> f32 {
    sanitize_sample(sample).clamp(-1.0, 1.0)
}

/// How many samples there are once `frames` more of `channels` are added to `held`,
/// when a file may decode to that many.
fn held_with(held: usize, frames: usize, channels: usize, most: usize) -> Result<usize, Undecoded> {
    let more = frames.checked_mul(channels);
    let held = more.and_then(|more| held.checked_add(more));
    held.filter(|held| *held <= most).ok_or(Undecoded::TooLong)
}

/// The audio of a RIFF WAVE file, which may be Ogg Vorbis in its data chunk.
fn wave(mut bytes: Vec<u8>) -> Result<SampleFrames, Undecoded> {
    let (mut format, mut data) = (None, None);
    for chunk in riff::wave(&bytes).into_iter().flatten() {
        match (&chunk.id, chunk.body) {
            (b"fmt ", [low, high, ..]) => format = Some(u16::from_le_bytes([*low, *high])),
            (b"data", body) => data = Some(chunk.at..chunk.at + body.len()),
            _ => {}
        }
    }
    let begins = |with: &[u8]| {
        data.clone()
            .is_some_and(|data| bytes[data].starts_with(with))
    };
    if !matches!(format, Some(0x674f | 0x6750 | 0x6771)) && !begins(b"OggS") {
        return stream(bytes, Some("wav"), MOST_SAMPLES);
    }
    let data = data.ok_or(Undecoded::NoAudio)?;
    let length = data.len();
    bytes.copy_within(data, 0);
    bytes.truncate(length);
    stream(bytes, Some("ogg"), MOST_SAMPLES)
}

/// The audio of a file in any form the stream decoders read, of no more than `most`
/// samples.
fn stream(bytes: Vec<u8>, extension: Option<&str>, most: usize) -> Result<SampleFrames, Undecoded> {
    let source = MediaSourceStream::new(
        Box::new(Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    if let Some(extension) = extension {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|refused| Undecoded::Unrecognised(Cause::of(refused)))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Undecoded::NoAudio)?;
    let track_id = track.id;
    let Some(CodecParameters::Audio(parameters)) = track.codec_params.clone() else {
        return Err(Undecoded::NoAudio);
    };
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&parameters, &AudioDecoderOptions::default())
        .map_err(|refused| Undecoded::Unsupported(Cause::of(refused)))?;

    let mut rate = parameters.sample_rate.unwrap_or(44_100);
    let mut left = Vec::new();
    let mut right: Option<Vec<f32>> = None;
    let mut interleaved: Vec<f32> = Vec::new();
    let mut layout = None;
    let ended = |failed: &StreamError| matches!(failed, StreamError::IoError(io) if io.kind() == std::io::ErrorKind::UnexpectedEof);
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) | Err(StreamError::ResetRequired) => break,
            Err(failed) if ended(&failed) => break,
            Err(failed) => return Err(Undecoded::Corrupt(Cause::of(failed))),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A packet that does not decode is passed over.
            Err(StreamError::DecodeError(_)) => continue,
            Err(failed) if ended(&failed) => break,
            Err(failed) => return Err(Undecoded::Corrupt(Cause::of(failed))),
        };
        let spec = decoded.spec().clone();
        rate = spec.rate();
        let channels = spec.channels().count().max(1);
        if layout.is_some_and(|first| first != (rate, channels)) {
            return Err(Undecoded::Uneven);
        }
        layout = Some((rate, channels));
        held_with(
            left.len().saturating_mul(channels),
            decoded.frames(),
            channels,
            most,
        )?;
        interleaved.clear();
        decoded.copy_to_vec_interleaved(&mut interleaved);
        if channels == 1 {
            left.extend(interleaved.iter().copied().map(kept));
        } else {
            // The first two channels of however many there are.
            let right = right.get_or_insert_with(Vec::new);
            for frame in interleaved.chunks_exact(channels) {
                left.push(kept(frame[0]));
                right.push(kept(frame[1]));
            }
        }
    }
    let right = right.map(Vec::into_boxed_slice);
    SampleFrames::new(rate, left.into_boxed_slice(), right).ok_or(Undecoded::Uneven)
}

/// The audio of a WavPack stream and what it states: a stream made from a WAV carries
/// that file's chunks, those before its audio in its first block and those after in its
/// last.
fn wavpack(bytes: &[u8]) -> Result<(SampleFrames, SampleMetadata), Undecoded> {
    const HEADER: usize = wavicle::block::HEADER_LEN;
    const RIFF_HEADER: u8 = 0x21;
    const RIFF_TRAILER: u8 = 0x22;

    // The stream ends with its last whole block; tags may follow it.
    let mut end = 0;
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut samples = 0;
    while bytes.len() >= end + HEADER && bytes[end..].starts_with(b"wvpk") {
        let Some(size) = le_u32(bytes, end + 4) else {
            break;
        };
        let block_end = end.saturating_add(size as usize).saturating_add(8);
        if block_end < end + HEADER || block_end > bytes.len() {
            break;
        }
        if let Ok(header) = wavicle::BlockHeader::parse(&bytes[end..block_end]) {
            // The whole stream is decoded at once, so what its blocks say they hold is
            // counted before any of it is.
            let channels = header.flags.output_channels() as usize;
            samples = held_with(
                samples,
                header.block_samples as usize,
                channels,
                MOST_SAMPLES,
            )?;
            let most = (MOST_SAMPLES / channels.max(1)) as u64;
            if header
                .total_samples
                .is_some_and(|frames| header.block_index == 0 && frames > most)
            {
                return Err(Undecoded::TooLong);
            }
            let metadata = &bytes[end + HEADER..block_end];
            let block = wavicle::Block { header, metadata };
            for part in block.sub_blocks().flatten() {
                match part.id {
                    RIFF_HEADER => before.extend_from_slice(part.data),
                    RIFF_TRAILER => after.extend_from_slice(part.data),
                    _ => {}
                }
            }
        }
        end = block_end;
    }
    if end < HEADER {
        return Err(Undecoded::Truncated);
    }

    let decoded = wavicle::decode_stream(&bytes[..end])
        .map_err(|refused| Undecoded::Corrupt(Cause::of(refused)))?;
    let channels = decoded.channels as usize;
    if channels == 0 {
        return Err(Undecoded::NoAudio);
    }
    let full_scale = (1_u64 << (decoded.bits_per_sample.clamp(8, 32) - 1)) as f32;
    let sample = |raw: i32| match decoded.is_float {
        true => kept(f32::from_bits(raw as u32)),
        false => (raw as f32 / full_scale).clamp(-1.0, 1.0),
    };
    let channel = |which: usize| -> Box<[f32]> {
        let frames = decoded.samples.chunks_exact(channels);
        frames.map(|frame| sample(frame[which])).collect()
    };
    let right = (channels > 1).then(|| channel(1));
    let audio =
        SampleFrames::new(decoded.sample_rate, channel(0), right).ok_or(Undecoded::Uneven)?;

    // The header ends where the audio began, so its last chunk has no body here and
    // the chunks after the audio are read on their own.
    let header = riff::wave(&before).into_iter().flatten();
    let stated = stated::read(header.chain(Chunks::after(&after, 0)));
    Ok((audio, stated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;
    use crate::fixture::{float_wave, stereo, tone};
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_notation::note::MidiNote;
    use cadence_sound::sample::{Loop, SampleSlice, SliceLabel};

    /// A sample committed with the demo song.
    const HAT: &[u8] = include_bytes!("../../../examples/demo/samples/cyber-hat.wav");
    const BASS: &[u8] = include_bytes!("../../../examples/demo/samples/reese-bass.wav");

    #[test]
    fn a_sample_is_decoded_with_what_its_file_states() {
        let bass = decode(BASS.to_vec(), None).unwrap();
        assert_eq!(bass.audio().sample_rate(), 48_000);
        assert!(bass.audio().right().is_some());
        assert!(bass.frames() > 48_000);
        assert_eq!(bass.peaks().len(), 512);
        assert_eq!(bass.stated().root, MidiNote::new(36));
        assert_eq!(
            bass.stated().looped,
            Loop::new(SampleLoopMode::Forward, 9_600, 67_576)
        );
    }

    #[test]
    fn floats_are_decoded_as_a_voice_reads_them() {
        let samples = [
            0.25,
            -0.25,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            2.5,
            -3.0,
            0.5,
        ];
        let read = decode(float_wave(48_000, 2, &samples), None).unwrap();
        assert_eq!(read.audio().left(), [0.25, 0.0, 0.0, -1.0]);
        assert_eq!(read.audio().right().unwrap(), [-0.25, 0.0, 1.0, 0.5]);
    }

    #[test]
    fn what_is_not_a_sample_is_not_decoded() {
        assert_eq!(
            decode(Vec::new(), Some("wav")).err(),
            Some(Undecoded::Empty)
        );
        let prose = decode(b"Not audio of any kind.".to_vec(), Some("wav"));
        assert!(
            matches!(prose, Err(Undecoded::Unrecognised(_))),
            "{prose:?}"
        );
        // A WAV with no audio in it, and one at a rate no sample is at.
        let silent = decode(float_wave(48_000, 1, &[]), None);
        assert_eq!(silent.err(), Some(Undecoded::NoFrames));
        for rate in [3_999, 384_001] {
            let read = decode(float_wave(rate, 1, &[0.5; 8]), None);
            assert_eq!(read.err(), Some(Undecoded::Rate(rate)));
        }
        for rate in [4_000, 384_000] {
            assert!(decode(float_wave(rate, 1, &[0.5; 8]), None).is_ok());
        }
        // A WAV that says it holds Ogg Vorbis and holds nothing, or holds what is not.
        let mut tagged = float_wave(48_000, 1, &[]);
        tagged[20..22].copy_from_slice(&0x674f_u16.to_le_bytes());
        tagged.truncate(12 + 8 + 16);
        assert_eq!(decode(tagged, None).err(), Some(Undecoded::NoAudio));
        let mut not_ogg = float_wave(48_000, 1, &[0.5; 8]);
        not_ogg[44..48].copy_from_slice(b"OggS");
        let read = decode(not_ogg, None);
        assert!(
            matches!(
                read,
                Err(Undecoded::Unrecognised(_) | Undecoded::Corrupt(_))
            ),
            "{read:?}"
        );
    }

    #[test]
    fn more_audio_than_a_sample_may_hold_is_refused_as_it_is_read() {
        assert_eq!(
            stream(HAT.to_vec(), Some("wav"), 8),
            Err(Undecoded::TooLong)
        );
        assert!(stream(HAT.to_vec(), Some("wav"), MOST_SAMPLES).is_ok());
        // A WavPack block of 32 bytes may say it holds any amount.
        let mut block = [0u8; 32];
        block[..4].copy_from_slice(b"wvpk");
        block[4..8].copy_from_slice(&24_u32.to_le_bytes());
        block[8..10].copy_from_slice(&0x410_u16.to_le_bytes());
        block[12..16].copy_from_slice(&500_000_000_u32.to_le_bytes());
        block[20..24].copy_from_slice(&1_u32.to_le_bytes());
        assert_eq!(decode(block.to_vec(), None).err(), Some(Undecoded::TooLong));
    }

    /// A WavPack stream of 16-bit audio, as its one block.
    fn packed(audio: &SampleFrames) -> Vec<u8> {
        let pcm = |sample: &f32| i32::from(cadence_dsp::math::quantize_pcm_i16(*sample));
        let (channels, samples): (u32, Vec<i32>) = match audio.right() {
            Some(right) => {
                let frames = audio.left().iter().zip(right);
                (
                    2,
                    frames
                        .flat_map(|(left, right)| [pcm(left), pcm(right)])
                        .collect(),
                )
            }
            None => (1, audio.left().iter().map(pcm).collect()),
        };
        let params = wavicle::encode::EncodeParams {
            channels,
            sample_rate: audio.sample_rate(),
            bits_per_sample: 16,
        };
        wavicle::encode_int(params, &samples).unwrap()
    }

    /// A WavPack block with one more part in it.
    fn with_part(mut block: Vec<u8>, id: u8, data: &[u8]) -> Vec<u8> {
        let odd = data.len() % 2 == 1;
        let words = data.len().div_ceil(2);
        block.push(id | if odd { 0x40 } else { 0 } | 0x80);
        block.extend_from_slice(&(words as u32).to_le_bytes()[..3]);
        block.extend_from_slice(data);
        block.extend(odd.then_some(0));
        let size = (block.len() - 8) as u32;
        block[4..8].copy_from_slice(&size.to_le_bytes());
        block
    }

    #[test]
    fn a_wavpack_stream_is_decoded_to_the_samples_it_was_made_from() {
        let sixteen_bit = |audio: &SampleFrames| {
            let wave = encode(audio, &SampleMetadata::default()).unwrap();
            decode(wave, None).unwrap().audio().clone()
        };
        for audio in [tone(700), stereo(700)] {
            let read = decode(packed(&audio), Some("wv")).unwrap();
            assert_eq!(read.audio(), &sixteen_bit(&audio));
            assert_eq!(read.stated(), &SampleMetadata::default());
        }
        // Tags after the last block are no part of the stream.
        let mut tagged = packed(&tone(700));
        tagged.extend_from_slice(b"APETAGEX and what follows it");
        assert_eq!(decode(tagged, None).unwrap().frames(), 700);
    }

    #[test]
    fn a_wavpack_stream_states_what_the_wav_it_was_made_from_did() {
        let audio = tone(700);
        let label = SliceLabel::salvaged("Tail");
        let stated = SampleMetadata {
            root: MidiNote::new(40),
            looped: Loop::new(SampleLoopMode::PingPong, 100, 600),
            slices: [SampleSlice { frame: 350, label }].into_iter().collect(),
            ..SampleMetadata::default()
        };
        // The WAV's bytes up to its audio, and its bytes after.
        let wave = encode(&audio, &stated).unwrap();
        let data = riff::wave(&wave)
            .unwrap()
            .find(|chunk| &chunk.id == b"data")
            .unwrap();
        let (before, after) = (&wave[..data.at], &wave[data.at + data.body.len()..]);
        assert!(!after.is_empty());

        let stream = with_part(with_part(packed(&audio), 0x21, before), 0x22, after);
        let read = decode(stream, None).unwrap();
        assert_eq!(read.stated(), &stated);
        assert_eq!(read.frames(), 700);
        // Chunks before the audio are read too.
        let early = [&before[..12], after, &before[12..]].concat();
        let stream = with_part(packed(&audio), 0x21, &early);
        assert_eq!(decode(stream, None).unwrap().stated(), &stated);
    }

    #[test]
    fn a_wavpack_stream_with_no_whole_block_is_not_decoded() {
        // A block that says it is shorter than its own header.
        let mut short = vec![0u8; 40];
        short[..4].copy_from_slice(b"wvpk");
        assert_eq!(decode(short, None).err(), Some(Undecoded::Truncated));
        // A block cut off before its end.
        let mut cut = packed(&tone(700));
        cut.truncate(cut.len() - 1);
        assert_eq!(decode(cut, None).err(), Some(Undecoded::Truncated));
    }
}
