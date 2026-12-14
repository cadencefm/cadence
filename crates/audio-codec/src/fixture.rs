//! Samples and files made up for tests.

use crate::riff;
use cadence_dsp::sampler_voice::SampleFrames;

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

/// A WAV of 32-bit floats, its channels interleaved.
pub(crate) fn float_wave(rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
    let block = channels * 4;
    let mut format = Vec::new();
    format.extend_from_slice(&3_u16.to_le_bytes());
    format.extend_from_slice(&channels.to_le_bytes());
    format.extend_from_slice(&rate.to_le_bytes());
    format.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    format.extend_from_slice(&block.to_le_bytes());
    format.extend_from_slice(&32_u16.to_le_bytes());
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    let length = riff::wave_length(8 + format.len() + 8 + data.len()).unwrap();
    let mut wave = riff::begin_wave(length);
    riff::write(&mut wave, b"fmt ", &format);
    riff::write(&mut wave, b"data", &data);
    wave
}
