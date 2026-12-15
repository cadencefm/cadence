//! A sample decoded from the bytes of its file: WAV (plain numbers, A-law, µ-law, or Ogg
//! Vorbis in its data chunk), WavPack, FLAC, Ogg Vorbis, MP3 and AIFF.
//!
//! A WAV, an AIFF and a WavPack stream are known by the header they begin with, and what
//! that header says of their channels is checked before a reader is handed them. A WAV of
//! plain numbers is read here, measured as a restate measures it; any other is handed to
//! a decoder. FLAC, Ogg and MP3 are found where their first frame or page is, which may
//! come after a tag. Audio is read at the level the file holds it, past full scale or
//! not, by the one range rule: a level past what 32 bits hold, as a 64-bit float or an
//! endless one may be, is the most they hold of its sign, and only what is no number is
//! made silence. How a WAV's audio is held is what its `fmt ` chunk says.

use crate::pcm::{self, held_level, Audio};
use crate::riff::{self, be_u16, le_u32, Chunks};
use crate::wav::{MOST_SAMPLES, RATES};
use crate::{aiff, stated};
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_sound::sample::{Cause, SampleData, SampleMetadata, Undecoded};
use std::io::Cursor;
use std::ops::RangeInclusive;
use symphonia::core::{
    codecs::{audio::AudioDecoderOptions, CodecParameters},
    errors::Error as StreamError,
    formats::{
        probe::{Hint, Probe},
        FormatOptions, FormatReader, TrackType,
    },
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
};
use symphonia::default::formats::{AiffReader, FlacReader, MpaReader, OggReader, WavReader};

/// How many channels a file may say it has. A sample keeps the first two.
const CHANNELS: RangeInclusive<u16> = 1..=32;

/// How many of a file's channels a sample keeps.
pub(crate) fn kept(channels: usize) -> usize {
    channels.min(2)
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
    } else if let Some(chunks) = riff::wave(&bytes) {
        let stated = stated::read(chunks.clone());
        let audio = match pcm::audio(chunks, MOST_SAMPLES)? {
            Audio::Plain(plain) => plain.read()?,
            Audio::Ogg { data, .. } => ogg(bytes, data)?,
            Audio::Coded(_) => stream(bytes, Reader::Wave, MOST_SAMPLES)?,
        };
        (audio, stated)
    } else if let Some(chunks) = riff::aiff(&bytes) {
        let common = chunks.clone().filter(|chunk| &chunk.id == b"COMM");
        said_channels(common.map(|chunk| be_u16(chunk.body, 0)))?;
        let stated = aiff::read(chunks);
        (stream(bytes, Reader::Aiff, MOST_SAMPLES)?, stated)
    } else {
        let extension = extension.map(str::to_ascii_lowercase);
        let reader = Reader::Found(extension.as_deref());
        let audio = stream(bytes, reader, MOST_SAMPLES)?;
        (audio, SampleMetadata::default())
    };
    if !RATES.contains(&audio.sample_rate()) {
        return Err(Undecoded::Rate(audio.sample_rate()));
    }
    SampleData::new(audio, stated).ok_or(Undecoded::NoFrames)
}

/// Refuses a file that says it has a number of channels outside what a sample's file
/// may have. A header that says none is left to its reader.
pub(crate) fn said_channels(said: impl IntoIterator<Item = Option<u16>>) -> Result<(), Undecoded> {
    let mut said = said.into_iter().flatten();
    match said.find(|channels| !CHANNELS.contains(channels)) {
        Some(channels) => Err(Undecoded::Channels(channels)),
        None => Ok(()),
    }
}

/// How many samples there are once `frames` more of `channels` are added to `held`,
/// when a file may decode to that many.
pub(crate) fn held_with(
    held: usize,
    frames: usize,
    channels: usize,
    most: usize,
) -> Result<usize, Undecoded> {
    let more = frames.checked_mul(channels);
    let held = more.and_then(|more| held.checked_add(more));
    held.filter(|held| *held <= most).ok_or(Undecoded::TooLong)
}

/// The Ogg Vorbis stream in this part of a WAV's bytes.
fn ogg(mut bytes: Vec<u8>, data: std::ops::Range<usize>) -> Result<SampleFrames, Undecoded> {
    let length = data.len();
    if bytes.get(data.clone()).is_none() {
        return Err(Undecoded::NoAudio);
    }
    bytes.copy_within(data, 0);
    bytes.truncate(length);
    stream(bytes, Reader::Found(Some("ogg")), MOST_SAMPLES)
}

/// Which reader a file's audio is read by.
#[derive(Clone, Copy)]
enum Reader<'a> {
    /// A WAV's, for bytes that begin as one.
    Wave,
    /// An AIFF's, for bytes that begin as one.
    Aiff,
    /// That of FLAC, Ogg or MP3, whichever is found first. The extension is the file's.
    Found(Option<&'a str>),
}

impl Reader<'_> {
    fn open<'s>(
        self,
        source: MediaSourceStream<'s>,
    ) -> symphonia::core::errors::Result<Box<dyn FormatReader + 's>> {
        let options = FormatOptions::default();
        match self {
            Self::Wave => Ok(Box::new(WavReader::try_new(source, options)?)),
            Self::Aiff => Ok(Box::new(AiffReader::try_new(source, options)?)),
            Self::Found(extension) => {
                let mut probe = Probe::new();
                probe.register_format::<FlacReader<'_>>();
                probe.register_format::<MpaReader<'_>>();
                probe.register_format::<OggReader<'_>>();
                let mut hint = Hint::new();
                if let Some(extension) = extension {
                    hint.with_extension(extension);
                }
                probe.probe(&hint, source, options, MetadataOptions::default())
            }
        }
    }
}

/// The audio of a file read by a reader of its kind, of no more than `most` samples in
/// the channels kept.
fn stream(bytes: Vec<u8>, reader: Reader<'_>, most: usize) -> Result<SampleFrames, Undecoded> {
    let source = MediaSourceStream::new(
        Box::new(Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    );
    let mut format = reader
        .open(source)
        .map_err(|refused| Undecoded::Unrecognised(Cause::new(&refused.to_string())))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Undecoded::NoAudio)?;
    let track_id = track.id;
    let Some(CodecParameters::Audio(parameters)) = track.codec_params.clone() else {
        return Err(Undecoded::NoAudio);
    };
    let count = |channels: usize| u16::try_from(channels).unwrap_or(u16::MAX);
    said_channels([parameters.channels.as_ref().map(|said| count(said.count()))])?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&parameters, &AudioDecoderOptions::default())
        .map_err(|refused| Undecoded::Unsupported(Cause::new(&refused.to_string())))?;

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
            Err(failed) => return Err(Undecoded::Corrupt(Cause::new(&failed.to_string()))),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A packet that does not decode is passed over.
            Err(StreamError::DecodeError(_)) => continue,
            Err(failed) if ended(&failed) => break,
            Err(failed) => return Err(Undecoded::Corrupt(Cause::new(&failed.to_string()))),
        };
        let spec = decoded.spec().clone();
        rate = spec.rate();
        let channels = spec.channels().count().max(1);
        said_channels([Some(count(channels))])?;
        if layout.is_some_and(|first| first != (rate, channels)) {
            return Err(Undecoded::Uneven);
        }
        layout = Some((rate, channels));
        let keeps = kept(channels);
        held_with(left.len() * keeps, decoded.frames(), keeps, most)?;
        interleaved.clear();
        decoded.copy_to_vec_interleaved(&mut interleaved);
        if channels == 1 {
            left.extend(
                interleaved
                    .iter()
                    .map(|level| held_level(f64::from(*level))),
            );
        } else {
            // The first two channels of however many there are.
            let right = right.get_or_insert_with(Vec::new);
            for frame in interleaved.chunks_exact(channels) {
                left.push(held_level(f64::from(frame[0])));
                right.push(held_level(f64::from(frame[1])));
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
            // counted before any of it is. It has one channel or two, and a sample keeps
            // both.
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
        .map_err(|refused| Undecoded::Corrupt(Cause::new(&refused.to_string())))?;
    let channels = decoded.channels as usize;
    if channels == 0 {
        return Err(Undecoded::NoAudio);
    }
    let full_scale = (1_u64 << (decoded.bits_per_sample.clamp(8, 32) - 1)) as f32;
    let sample = |raw: i32| match decoded.is_float {
        true => held_level(f64::from(f32::from_bits(raw as u32))),
        false => raw as f32 / full_scale,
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
    use crate::fixture::{aiff, cue, cues, float_wave, format, pcm_wave, stereo, tone, wave_of};
    use crate::stated::cues::MOST_CUES;
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_notation::note::MidiNote;
    use cadence_sound::instrument::{KeyRange, MidiVelocities};
    use cadence_sound::sample::{Loop, SampleSlice, SliceLabel, Tuning};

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
        assert_eq!(bass.stated().tuning.key(), MidiNote::new(36));
        assert_eq!(
            bass.stated().looped,
            Loop::new(SampleLoopMode::Forward, 9_600, 67_576)
        );
    }

    #[test]
    fn floats_are_read_at_their_level_an_endless_one_at_the_most_32_bits_hold() {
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
        // What is no number is silence.
        assert_eq!(read.audio().left(), [0.25, 0.0, -f32::MAX, -3.0]);
        assert_eq!(read.audio().right().unwrap(), [-0.25, f32::MAX, 2.5, 0.5]);

        // As a WavPack stream of floats.
        let packed = wavicle::encode_float(2, 48_000, &[0.25, -0.25, 8.0, -1.5]).unwrap();
        let read = decode(packed, Some("wv")).unwrap();
        assert_eq!(read.audio().left(), [0.25, 8.0]);
        assert_eq!(read.audio().right().unwrap(), [-0.25, -1.5]);
    }

    #[test]
    fn a_file_that_says_it_has_no_channels_or_more_than_thirty_two_is_refused() {
        // Two frames of six channels, of which the first two are kept.
        let six = [100, 200, 1, 2, 3, 4, 300, 400, 5, 6, 7, 8];
        let read = decode(pcm_wave(48_000, 6, &six), None).unwrap();
        let level = |sample: i16| f32::from(sample) / 32_768.0;
        assert_eq!(read.audio().left(), [level(100), level(300)]);
        assert_eq!(read.audio().right().unwrap(), [level(200), level(400)]);

        for channels in [0, 33, 32_768, 65_535] {
            let wave = pcm_wave(48_000, channels, &[1_000; 96]);
            let read = decode(wave, None);
            assert_eq!(read.err(), Some(Undecoded::Channels(channels)));
            let read = decode(aiff(channels, &[1_000; 96], &[]), Some("aif"));
            assert_eq!(read.err(), Some(Undecoded::Channels(channels)));
        }
        let most = decode(aiff(32, &[1_000; 96], &[]), None).unwrap();
        assert_eq!((most.frames(), most.audio().right().is_some()), (3, true));
        // A WAV is read only from its header, so one after other bytes is not.
        let after = [&b"junk"[..], &pcm_wave(48_000, 32_768, &[1_000; 96])].concat();
        let read = decode(after, Some("wav"));
        assert!(matches!(read, Err(Undecoded::Unrecognised(_))), "{read:?}");
    }

    #[test]
    fn only_the_channels_a_sample_keeps_count_towards_how_long_it_may_be() {
        let six = pcm_wave(48_000, 6, &[1_000; 6 * 100]);
        assert!(stream(six.clone(), Reader::Wave, 200).is_ok());
        assert_eq!(stream(six, Reader::Wave, 199), Err(Undecoded::TooLong));
        let mono = pcm_wave(48_000, 1, &[1_000; 100]);
        assert!(stream(mono.clone(), Reader::Wave, 100).is_ok());
        assert_eq!(stream(mono, Reader::Wave, 99), Err(Undecoded::TooLong));
    }

    /// The body of an `INST` chunk: a key, how far off it, the keys and velocities it
    /// plays on, a gain, and how its two loops go between which markers.
    fn instrument(said: [u8; 6], sustain: [u16; 3], release: [u16; 3]) -> Vec<u8> {
        let mut body = said.to_vec();
        body.extend_from_slice(&(-3_i16).to_be_bytes());
        body.extend(sustain.iter().chain(&release).flat_map(|n| n.to_be_bytes()));
        body
    }

    /// The body of a `MARK` chunk of markers, each with its identity, where it is and its
    /// name.
    fn markers(marks: &[(u16, u32, &str)]) -> Vec<u8> {
        let mut body = (marks.len() as u16).to_be_bytes().to_vec();
        for (id, position, name) in marks {
            body.extend_from_slice(&id.to_be_bytes());
            body.extend_from_slice(&position.to_be_bytes());
            body.push(name.len() as u8);
            body.extend_from_slice(name.as_bytes());
            body.extend((name.len() % 2 == 0).then_some(0));
        }
        body
    }

    #[test]
    fn an_aiff_states_its_key_its_range_its_loop_and_its_slices() {
        let sound = [1_000; 1_000];
        let fine = (-12_i8) as u8;
        let marks = markers(&[
            (1, 100, "Loop start"),
            (2, 600, "Loop end"),
            (3, 300, "Snare\0and what a name holds past its end"),
            (4, 50, "Kick"),
            (5, 0, ""),
        ]);
        let inst = instrument([48, fine, 36, 60, 1, 127], [1, 1, 2], [0, 0, 0]);
        let file = aiff(1, &sound, &[(b"INST", &inst), (b"MARK", &marks)]);
        let read = decode(file, Some("aif")).unwrap();
        assert_eq!(read.frames(), 1_000);
        let slice = |frame, label| SampleSlice {
            frame,
            label: SliceLabel::salvaged(label),
        };
        let stated = SampleMetadata {
            tuning: Tuning::nearest(MidiNote::new(48), -12.0),
            keys: KeyRange::new(36, 60),
            velocities: MidiVelocities::new(1, 127),
            looped: Loop::new(SampleLoopMode::Forward, 100, 600),
            slices: [slice(0, ""), slice(50, "Kick"), slice(300, "Snare")]
                .into_iter()
                .collect(),
        };
        assert_eq!(read.stated(), &stated);

        // Forward and back; and a loop whose ends are not markers, or are the wrong way
        // round, or that does not go, is none.
        let looped = |sustain| {
            let inst = instrument([60, 0, 0, 127, 0, 127], sustain, [0, 0, 0]);
            let file = aiff(1, &sound, &[(b"MARK", &marks), (b"INST", &inst)]);
            decode(file, None).unwrap().stated().looped
        };
        assert_eq!(
            looped([2, 1, 2]),
            Loop::new(SampleLoopMode::PingPong, 100, 600)
        );
        assert_eq!(looped([1, 2, 1]), None);
        assert_eq!(looped([1, 1, 9]), None);
        assert_eq!(looped([0, 1, 2]), None);
        // The release loop's markers are not slices either.
        let inst = instrument([60, 0, 0, 127, 0, 127], [0, 0, 0], [1, 3, 4]);
        let file = aiff(1, &sound, &[(b"INST", &inst), (b"MARK", &marks)]);
        let read = decode(file, None).unwrap();
        let frames: Vec<_> = read.stated().slices.iter().map(|s| s.frame).collect();
        assert_eq!(frames, [0, 100, 600]);
        // An AIFF of nothing but its audio states nothing.
        let plain = decode(aiff(1, &sound, &[]), None).unwrap();
        assert_eq!(plain.stated(), &SampleMetadata::default());
    }

    #[test]
    fn no_more_cue_points_are_read_from_a_file_than_the_most() {
        // The most from one chunk, all late in the audio, and one at its start from
        // another.
        let late: Vec<(u32, u32)> = (0..MOST_CUES as u32).map(|n| (n + 1, 4_000 + n)).collect();
        let late = cues(MOST_CUES as u32, &late, &[]);
        let early = cues(1, &[(99_999, 0)], &[]);
        let wave = |chunks: &[(&[u8; 4], &[u8])]| {
            let (format, data) = (format(1, 1, 48_000, 16), vec![0; 2 * 9_000]);
            let mut all: Vec<(&[u8; 4], &[u8])> = vec![(b"fmt ", &format), (b"data", &data)];
            all.extend_from_slice(chunks);
            wave_of(&all)
        };
        let read = decode(wave(&[(b"cue ", &late), (b"cue ", &early)]), None).unwrap();
        assert_eq!(read.stated().slices.first().map(|s| s.frame), Some(4_000));
        // One fewer, and the one at the start is read.
        let fewer: Vec<(u32, u32)> = (1..MOST_CUES as u32).map(|n| (n, 4_000 + n)).collect();
        let fewer = cues(MOST_CUES as u32 - 1, &fewer, &[]);
        let read = decode(wave(&[(b"cue ", &fewer), (b"cue ", &early)]), None).unwrap();
        assert_eq!(read.stated().slices.first().map(|s| s.frame), Some(0));
        assert_eq!(cue(1, 0).len(), 24);

        // So of the markers of an AIFF that may be slices: a loop's markers are not
        // slices, and do not count.
        let mark = |id: u16, position: u32| {
            [&id.to_be_bytes()[..], &position.to_be_bytes(), &[0, 0]].concat()
        };
        let most = MOST_CUES as u16;
        let marked = |count: u16, looped: bool| {
            let loops = [mark(1, 100), mark(2, 600)];
            let late = (0..count).flat_map(|n| mark(n + 3, 4_000 + u32::from(n)));
            let early = mark(most + 9, 0);
            let all: Vec<u8> = loops
                .concat()
                .into_iter()
                .chain(late)
                .chain(early)
                .collect();
            let marks = [&(count + 3).to_be_bytes()[..], &all].concat();
            let sustain = if looped { [1, 1, 2] } else { [0, 0, 0] };
            let inst = instrument([60, 0, 0, 127, 0, 127], sustain, [0, 0, 0]);
            let file = aiff(1, &[0; 9_000], &[(b"INST", &inst), (b"MARK", &marks)]);
            aiff::read(riff::aiff(&file).unwrap())
                .slices
                .first()
                .map(|s| s.frame)
        };
        // With the loop's two markers, the most that may be slices and one more.
        assert_eq!(marked(most - 1, true), Some(0));
        assert_eq!(marked(most, true), Some(4_000));
        // With no loop, its markers are slices like any other.
        assert_eq!(marked(most - 3, false), Some(0));
        assert_eq!(marked(most - 2, false), Some(100));
    }

    #[test]
    fn the_first_instrument_chunk_of_an_aiff_that_says_anything_is_the_samples() {
        let inst = |key: u8| [key, 0, 0, 127, 0, 127, 0, 0];
        let key = |chunks: &[(&[u8; 4], &[u8])]| {
            let file = aiff(1, &[0; 8], chunks);
            aiff::read(riff::aiff(&file).unwrap()).tuning.key()
        };
        assert_eq!(
            key(&[(b"INST", &inst(40)), (b"INST", &inst(70))]),
            MidiNote::new(40)
        );
        // One too short to give a key is passed over, and so is one that says nothing:
        // no key, nothing off it, every key and every velocity, and no loop.
        assert_eq!(
            key(&[(b"INST", &[30]), (b"INST", &inst(70))]),
            MidiNote::new(70)
        );
        let nothing = [0xFF, 0, 0, 127, 0, 127, 0, 0];
        assert_eq!(
            key(&[(b"INST", &nothing), (b"INST", &inst(70))]),
            MidiNote::new(70)
        );
        // One with a loop that plays says something.
        let looped = instrument([0xFF, 0, 0, 127, 0, 127], [1, 1, 2], [0, 0, 0]);
        assert_eq!(key(&[(b"INST", &looped), (b"INST", &inst(70))]), None);
    }

    #[test]
    fn no_more_plain_audio_is_decoded_than_a_sample_may_hold() {
        // A byte to a sample: as many as a sample may hold, and one more.
        let eight_bit = |samples: usize| {
            let (format, data) = (format(1, 1, 48_000, 8), vec![128; samples]);
            wave_of(&[(b"fmt ", &format), (b"data", &data)])
        };
        let one_more = decode(eight_bit(MOST_SAMPLES + 1), None);
        assert_eq!(one_more.err(), Some(Undecoded::TooLong));
        assert_eq!(
            decode(eight_bit(4_000), None).map(|read| read.frames()),
            Ok(4_000)
        );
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
        not_ogg[20..22].copy_from_slice(&0x674f_u16.to_le_bytes());
        let read = decode(not_ogg, None);
        assert!(
            matches!(
                read,
                Err(Undecoded::Unrecognised(_) | Undecoded::Corrupt(_))
            ),
            "{read:?}"
        );
        // Floats that begin as an Ogg stream does are floats, as the format says.
        let mut begun = float_wave(48_000, 1, &[0.5; 8]);
        begun[44..48].copy_from_slice(b"OggS");
        let read = decode(begun, None).map(|sample| sample.audio().left()[1]);
        assert_eq!(read, Ok(0.5));
    }

    #[test]
    fn more_audio_than_a_sample_may_hold_is_refused_as_it_is_read() {
        assert_eq!(
            stream(HAT.to_vec(), Reader::Wave, 8),
            Err(Undecoded::TooLong)
        );
        assert!(stream(HAT.to_vec(), Reader::Wave, MOST_SAMPLES).is_ok());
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
        let pcm = |sample: &f32| i32::from(crate::wav::quantize_pcm_i16(*sample));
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
            tuning: Tuning::nearest(MidiNote::new(40), 0.0),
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
