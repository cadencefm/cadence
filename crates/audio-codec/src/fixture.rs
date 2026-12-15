//! Samples and files made up for tests.

use crate::riff;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_notation::note::MidiNote;
use cadence_sound::sample::{SampleSlice, SliceLabel, Tuning};

/// A slice at a frame, labelled with what this text makes a label of.
pub(crate) fn slice(frame: usize, label: &str) -> SampleSlice {
    let label = SliceLabel::salvaged(label);
    SampleSlice { frame, label }
}

/// A pitch `cents` off `key`, as a tuning holds it.
pub(crate) fn tuned(key: u8, cents: f64) -> Tuning {
    Tuning::nearest(MidiNote::new(key), cents)
}

/// Numbers as little-endian bytes, one after another.
pub(crate) fn words(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// A note in an `adtl` list about the cue point with this identity.
pub(crate) fn noted(list: &mut Vec<u8>, id: &[u8; 4], cue: u32, text: &[u8]) {
    riff::write(list, id, &[&cue.to_le_bytes()[..], text].concat());
}

/// The body of an `adtl` list of these notes: each its kind, the identity it is about,
/// and its text.
pub(crate) fn adtl(notes: &[(&[u8; 4], u32, &[u8])]) -> Vec<u8> {
    let mut list = b"adtl".to_vec();
    for (kind, id, text) in notes {
        noted(&mut list, kind, *id, text);
    }
    list
}

/// One cue point, at a frame of the data.
pub(crate) fn cue(id: u32, frame: u32) -> Vec<u8> {
    [words(&[id, frame]), b"data".to_vec(), words(&[0, 0, frame])].concat()
}

/// The body of a `cue ` chunk that declares `declared` cue points and holds these, each
/// an identity and a frame, then these bytes.
pub(crate) fn cues(declared: u32, points: &[(u32, u32)], after: &[u8]) -> Vec<u8> {
    let points = points.iter().flat_map(|(id, frame)| cue(*id, *frame));
    [words(&[declared]), points.collect(), after.to_vec()].concat()
}

/// The body of a `smpl` chunk of a sample at 48 kHz recorded at `key`, with these loops,
/// each its identity, its kind, its first and last frames, its fraction and its play
/// count, then these bytes.
pub(crate) fn smpl(key: u32, loops: &[[u32; 6]], after: &[u8]) -> Vec<u8> {
    let header = [0, 0, 20_833, key, 0, 0, 0, loops.len() as u32, 0];
    let loops: Vec<u8> = loops.iter().flat_map(|looped| words(looped)).collect();
    [words(&header), loops, after.to_vec()].concat()
}

/// The body of a `smpl` chunk of a sample at 48 kHz recorded at `key`, and this many
/// parts of a semitone in 4,294,967,296 above it, with no loop.
pub(crate) fn above(key: u32, parts: u32) -> Vec<u8> {
    let mut body = smpl(key, &[], &[]);
    body[16..20].copy_from_slice(&parts.to_le_bytes());
    body
}

/// A WAV of `frames` frames of silence in one channel at 48 kHz, 16 bits to a sample,
/// with these chunks after its audio.
pub(crate) fn silent(frames: usize, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let (format, data) = (format(1, 1, 48_000, 16), vec![0; frames * 2]);
    let mut all: Vec<(&[u8; 4], &[u8])> = vec![(b"fmt ", &format), (b"data", &data)];
    all.extend_from_slice(chunks);
    wave_of(&all)
}

/// A channel of made-up audio that repeats every 200 frames.
fn channel(frames: usize, shift: usize) -> Box<[f32]> {
    let sample = |frame: usize| ((frame * 37 + shift) % 200) as f32 / 100.0 - 1.0;
    (0..frames).map(sample).collect()
}

/// One channel of audio at a sample rate.
pub(crate) fn at_rate(rate: u32, frames: usize) -> SampleFrames {
    SampleFrames::new(rate, channel(frames, 0), None).unwrap()
}

/// One channel of audio at 48 kHz.
pub(crate) fn tone(frames: usize) -> SampleFrames {
    at_rate(48_000, frames)
}

/// Two channels of audio at 48 kHz.
pub(crate) fn stereo(frames: usize) -> SampleFrames {
    SampleFrames::new(48_000, channel(frames, 0), Some(channel(frames, 11))).unwrap()
}

/// A WAV with one more chunk after the rest.
pub(crate) fn appended(mut wave: Vec<u8>, id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    riff::write(&mut wave, id, body);
    let stated = (wave.len() - 8) as u32;
    wave[4..8].copy_from_slice(&stated.to_le_bytes());
    wave
}

/// Whether a WAV has a chunk of this name.
pub(crate) fn has(wave: &[u8], id: &[u8; 4]) -> bool {
    riff::wave(wave).unwrap().any(|chunk| &chunk.id == id)
}

/// A WAV of these chunks, in order.
pub(crate) fn wave_of(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, chunk) in chunks {
        riff::write(&mut body, id, chunk);
    }
    let mut wave = riff::begin_wave(riff::wave_length(body.len()).unwrap());
    wave.extend_from_slice(&body);
    wave
}

/// The body of a `fmt ` chunk: the form of the audio, how many channels it says it has,
/// its rate, and how many bits each sample is.
pub(crate) fn format(form: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let block = channels.wrapping_mul(bits / 8);
    let mut format = Vec::new();
    format.extend_from_slice(&form.to_le_bytes());
    format.extend_from_slice(&channels.to_le_bytes());
    format.extend_from_slice(&rate.to_le_bytes());
    format.extend_from_slice(&rate.wrapping_mul(u32::from(block)).to_le_bytes());
    format.extend_from_slice(&block.to_le_bytes());
    format.extend_from_slice(&bits.to_le_bytes());
    format
}

/// A WAV of 16-bit samples that says it has this many channels, its samples interleaved.
pub(crate) fn pcm_wave(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    wave_of(&[(b"fmt ", &format(1, channels, rate, 16)), (b"data", &data)])
}

/// A WAV of 32-bit floats, its channels interleaved.
pub(crate) fn float_wave(rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    wave_of(&[(b"fmt ", &format(3, channels, rate, 32)), (b"data", &data)])
}

/// An AIFF of 16-bit samples at 48 kHz that says it has this many channels, its samples
/// interleaved, with these chunks before its audio.
pub(crate) fn aiff(channels: u16, samples: &[i16], chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let frames = samples.len() / usize::from(channels.max(1));
    let mut common = channels.to_be_bytes().to_vec();
    common.extend_from_slice(&(frames as u32).to_be_bytes());
    common.extend_from_slice(&16_u16.to_be_bytes());
    // 48,000 as an 80-bit float: an exponent of 15 and the number at the top of 64 bits.
    common.extend_from_slice(&(16_383_u16 + 15).to_be_bytes());
    common.extend_from_slice(&(48_000_u64 << 48).to_be_bytes());
    let mut sound = vec![0; 8];
    sound.extend(samples.iter().flat_map(|sample| sample.to_be_bytes()));

    let mut body = b"AIFF".to_vec();
    let mut put = |id: &[u8; 4], chunk: &[u8]| {
        body.extend_from_slice(id);
        body.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        body.extend_from_slice(chunk);
        body.extend((chunk.len() % 2 == 1).then_some(0));
    };
    put(b"COMM", &common);
    for (id, chunk) in chunks {
        put(id, chunk);
    }
    put(b"SSND", &sound);
    let mut file = b"FORM".to_vec();
    file.extend_from_slice(&(body.len() as u32).to_be_bytes());
    file.extend_from_slice(&body);
    file
}
