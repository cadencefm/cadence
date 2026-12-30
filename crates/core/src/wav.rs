//! The WAV writer behind song exports, stems, bounces, recordings and edited samples. It owns the
//! header, the rounding to each depth and the size limit.
use crate::dsp::{
    pcm_i16_level, quantize_pcm_i16, quantize_pcm_i24, sanitize_sample, Dither, PCM_24_MAX,
};
use crate::sampler::SAMPLE_RATES;
use anyhow::{ensure, Context, Result};
use std::io::Write;

crate::define_choice_enum! {
    /// How many bits a WAV file keeps for each sample.
    #[derive(Default)]
    pub enum WavDepth {
        Pcm16 => ("16_bit", "16-bit", ["16"]),
        #[default]
        Pcm24 => ("24_bit", "24-bit", ["24"]),
        Float32 => ("32_bit_float", "32-bit float", ["32", "float"]),
    }
}

/// How a WAV file stores its samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    Pcm16 {
        dither: bool,
    },
    Pcm24,
    /// Holds what the engine computed, including peaks above full scale. Every 16-bit and 24-bit
    /// level fits exactly, so sound that comes back into a song loses nothing on the way.
    Float32,
}

impl WavFormat {
    /// `dither` applies at 16 bits only. The finer depths have nothing to gain from it.
    pub fn new(depth: WavDepth, dither: bool) -> Self {
        match depth {
            WavDepth::Pcm16 => Self::Pcm16 { dither },
            WavDepth::Pcm24 => Self::Pcm24,
            WavDepth::Float32 => Self::Float32,
        }
    }

    pub fn depth(self) -> WavDepth {
        match self {
            Self::Pcm16 { .. } => WavDepth::Pcm16,
            Self::Pcm24 => WavDepth::Pcm24,
            Self::Float32 => WavDepth::Float32,
        }
    }

    /// Whether peaks above full scale are cut off.
    pub fn clips(self) -> bool {
        match self {
            Self::Pcm16 { .. } | Self::Pcm24 => true,
            Self::Float32 => false,
        }
    }

    fn bytes_per_sample(self) -> u16 {
        match self {
            Self::Pcm16 { .. } => 2,
            Self::Pcm24 => 3,
            Self::Float32 => 4,
        }
    }
}

/// What a WAV file is before its samples arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavSpec {
    pub format: WavFormat,
    pub sample_rate: u32,
    pub frames: u64,
    /// Files meant to be mixed together, such as stems, each need a number of their own. The
    /// [dither](Dither::new) in them then stays separate noise.
    pub dither_stream: u32,
}

impl WavSpec {
    /// Refuse a file that a WAV can't be, before there is anything on disk to clean up.
    pub fn check(self, channels: u16) -> Result<()> {
        Layout::new(self, channels, 0).map(|_| ())
    }
}

/// The parts of a WAV around its audio.
struct Layout {
    fmt: Vec<u8>,
    audio_bytes: u32,
    riff_bytes: u32,
}

impl Layout {
    fn new(spec: WavSpec, channels: u16, chunk_bytes: usize) -> Result<Self> {
        ensure!(
            SAMPLE_RATES.contains(&spec.sample_rate),
            "WAV sample rate must be between {} and {} Hz",
            SAMPLE_RATES.start(),
            SAMPLE_RATES.end()
        );
        ensure!(spec.frames > 0, "A WAV needs at least one frame");
        let block = channels
            .checked_mul(spec.format.bytes_per_sample())
            .context("Too many WAV channels")?;
        let fmt = fmt_chunk(spec, channels, block);
        let around_audio = (12 + fmt.len() + chunk_bytes) as u64;
        let sizes = spec.frames.checked_mul(u64::from(block)).and_then(|audio| {
            let riff = audio.checked_add(audio % 2)?.checked_add(around_audio)?;
            Some((u32::try_from(audio).ok()?, u32::try_from(riff).ok()?))
        });
        let (audio_bytes, riff_bytes) = sizes
            .context("A WAV can hold up to 4 GiB; reduce duration, sample rate or bit depth")?;
        Ok(Self {
            fmt,
            audio_bytes,
            riff_bytes,
        })
    }
}

/// Writes a WAV of `CHANNELS` channels one frame at a time.
#[must_use = "a WAV is complete once `finish` succeeds"]
pub struct WavWriter<W, const CHANNELS: usize> {
    out: W,
    quantizer: Quantizer,
    frames_left: u64,
    /// RIFF chunks that follow the audio, after the padding that an odd length needs.
    after_audio: Vec<u8>,
}

enum Quantizer {
    Pcm16,
    Dithered(Dither),
    Pcm24,
    Float32,
}

impl<W: Write, const CHANNELS: usize> WavWriter<W, CHANNELS> {
    /// Write the header to `out`. `chunks` are complete RIFF chunks, such as loop points and cue
    /// markers, to follow the audio.
    pub fn new(mut out: W, spec: WavSpec, chunks: &[u8]) -> Result<Self> {
        let layout = Layout::new(spec, u16::try_from(CHANNELS)?, chunks.len())?;
        let mut after_audio = vec![0; (layout.audio_bytes % 2) as usize];
        after_audio.extend_from_slice(chunks);
        out.write_all(b"RIFF")?;
        out.write_all(&layout.riff_bytes.to_le_bytes())?;
        out.write_all(b"WAVE")?;
        out.write_all(&layout.fmt)?;
        out.write_all(b"data")?;
        out.write_all(&layout.audio_bytes.to_le_bytes())?;
        Ok(Self {
            out,
            quantizer: match spec.format {
                WavFormat::Pcm16 { dither: false } => Quantizer::Pcm16,
                WavFormat::Pcm16 { dither: true } => {
                    Quantizer::Dithered(Dither::new(spec.dither_stream))
                }
                WavFormat::Pcm24 => Quantizer::Pcm24,
                WavFormat::Float32 => Quantizer::Float32,
            },
            frames_left: spec.frames,
            after_audio,
        })
    }

    /// Store one frame and return it as the file now holds it, where 1.0 is full scale.
    #[inline]
    pub fn write_frame(&mut self, frame: [f32; CHANNELS]) -> Result<[f64; CHANNELS]> {
        self.frames_left = self
            .frames_left
            .checked_sub(1)
            .context("More audio than the WAV header announced")?;
        let mut stored = [0.0; CHANNELS];
        for (stored, sample) in stored.iter_mut().zip(frame) {
            *stored = self.quantizer.write(&mut self.out, sample)?;
        }
        Ok(stored)
    }

    /// Write what follows the audio and hand back `out`.
    pub fn finish(mut self) -> Result<W> {
        ensure!(
            self.frames_left == 0,
            "The audio ended {} frames before the WAV did",
            self.frames_left
        );
        self.out.write_all(&self.after_audio)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl Quantizer {
    #[inline]
    fn write(&mut self, out: &mut impl Write, sample: f32) -> std::io::Result<f64> {
        let mut pcm16 = |level: i16| {
            out.write_all(&level.to_le_bytes())?;
            Ok(pcm_i16_level(level))
        };
        match self {
            Self::Pcm16 => pcm16(quantize_pcm_i16(sample)),
            Self::Dithered(dither) => pcm16(dither.quantize_pcm_i16(sample)),
            Self::Pcm24 => {
                let level = quantize_pcm_i24(sample);
                out.write_all(&level.to_le_bytes()[..3])?;
                Ok(f64::from(level) / PCM_24_MAX)
            }
            Self::Float32 => {
                let sample = sanitize_sample(sample);
                out.write_all(&sample.to_le_bytes())?;
                Ok(f64::from(sample))
            }
        }
    }
}

/// The plain header at 16 bits, which every program reads, and `WAVE_FORMAT_EXTENSIBLE` above it,
/// as the format requires.
fn fmt_chunk(spec: WavSpec, channels: u16, block: u16) -> Vec<u8> {
    const PCM: u16 = 1;
    const IEEE_FLOAT: u16 = 3;
    const EXTENSIBLE: u16 = 0xfffe;
    /// What follows the format code in a `KSDATAFORMAT_SUBTYPE` identifier.
    const SUBTYPE: [u8; 14] = [0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];
    let bits = spec.format.bytes_per_sample() * 8;
    let (code, extensible) = match spec.format {
        WavFormat::Pcm16 { .. } => (PCM, false),
        WavFormat::Pcm24 => (PCM, true),
        WavFormat::Float32 => (IEEE_FLOAT, true),
    };
    let mut body = Vec::with_capacity(40);
    body.extend_from_slice(&if extensible { EXTENSIBLE } else { code }.to_le_bytes());
    body.extend_from_slice(&channels.to_le_bytes());
    body.extend_from_slice(&spec.sample_rate.to_le_bytes());
    body.extend_from_slice(&(spec.sample_rate * u32::from(block)).to_le_bytes());
    body.extend_from_slice(&block.to_le_bytes());
    body.extend_from_slice(&bits.to_le_bytes());
    if extensible {
        const LEFT_AND_RIGHT: u32 = 0b11;
        const CENTER: u32 = 0b100;
        let speakers = match channels {
            1 => CENTER,
            2 => LEFT_AND_RIGHT,
            _ => 0,
        };
        body.extend_from_slice(&22_u16.to_le_bytes());
        body.extend_from_slice(&bits.to_le_bytes());
        body.extend_from_slice(&speakers.to_le_bytes());
        body.extend_from_slice(&code.to_le_bytes());
        body.extend_from_slice(&SUBTYPE);
    }
    let mut chunk = b"fmt ".to_vec();
    chunk.extend_from_slice(&(body.len() as u32).to_le_bytes());
    chunk.extend_from_slice(&body);
    chunk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::decode_sample_bytes;

    const FORMATS: [WavFormat; 4] = [
        WavFormat::Pcm16 { dither: false },
        WavFormat::Pcm16 { dither: true },
        WavFormat::Pcm24,
        WavFormat::Float32,
    ];

    fn spec(format: WavFormat, frames: usize) -> WavSpec {
        WavSpec {
            format,
            sample_rate: 48_000,
            frames: frames as u64,
            dither_stream: 0,
        }
    }

    fn write<const N: usize>(format: WavFormat, frames: &[[f32; N]]) -> (Vec<u8>, Vec<[f64; N]>) {
        let mut wav = WavWriter::new(Vec::new(), spec(format, frames.len()), &[]).unwrap();
        let stored = frames
            .iter()
            .map(|&frame| wav.write_frame(frame).unwrap())
            .collect();
        (wav.finish().unwrap(), stored)
    }

    #[test]
    fn another_wav_library_reads_back_the_values_the_writer_reported() {
        let frames: Vec<[f32; 2]> = (0..999)
            .map(|i| {
                let phase = i as f32 * 0.037;
                [1.4 * phase.sin(), 0.3 * (phase * 1.7).cos()]
            })
            .collect();
        for format in FORMATS {
            let (bytes, stored) = write(format, &frames);
            let mut reader = hound::WavReader::new(bytes.as_slice()).unwrap();
            assert_eq!(reader.duration() as usize, frames.len());
            assert_eq!(reader.spec().sample_rate, 48_000);
            assert_eq!(reader.spec().bits_per_sample, format.bytes_per_sample() * 8);
            let read: Vec<f64> = match format {
                WavFormat::Float32 => reader
                    .samples::<f32>()
                    .map(|sample| f64::from(sample.unwrap()))
                    .collect(),
                WavFormat::Pcm16 { .. } | WavFormat::Pcm24 => {
                    let full_scale = (1_i64 << (reader.spec().bits_per_sample - 1)) - 1;
                    reader
                        .samples::<i32>()
                        .map(|sample| f64::from(sample.unwrap()) / full_scale as f64)
                        .collect()
                }
            };
            assert_eq!(read, stored.concat(), "{format:?}");
            let peak = read.iter().fold(0.0_f64, |peak, s| peak.max(s.abs()));
            assert_eq!(peak > 1.0, !format.clips(), "{format:?} peaks at {peak}");
        }
    }

    /// How much of a tone too quiet for a 16-bit step is still in the file.
    #[test]
    fn a_tail_below_the_last_step_survives_unless_16_bit_is_plain() {
        let tone: Vec<[f32; 1]> = (0..48_000)
            .map(|i| [8e-6 * (i as f32 * 0.05).sin()])
            .collect();
        let kept = |format| {
            let (_, stored) = write(format, &tone);
            let energy: f64 = tone.iter().map(|[x]| f64::from(*x).powi(2)).sum();
            let shared: f64 = tone
                .iter()
                .zip(&stored)
                .map(|([x], [y])| f64::from(*x) * y)
                .sum();
            shared / energy
        };
        assert_eq!(kept(WavFormat::Pcm16 { dither: false }), 0.0);
        for format in [
            WavFormat::Pcm16 { dither: true },
            WavFormat::Pcm24,
            WavFormat::Float32,
        ] {
            let kept = kept(format);
            assert!((kept - 1.0).abs() < 0.1, "{format:?} kept {kept}");
        }
    }

    #[test]
    fn mono_plays_from_the_middle_and_stereo_from_both_sides() {
        fn speakers<const N: usize>(format: WavFormat) -> u32 {
            let (bytes, _) = write(format, &[[0.5; N]]);
            u32::from_le_bytes(bytes[40..44].try_into().unwrap())
        }
        for format in [WavFormat::Pcm24, WavFormat::Float32] {
            assert_eq!(speakers::<1>(format), 0x4, "front center");
            assert_eq!(speakers::<2>(format), 0x1 | 0x2, "front left and right");
        }
    }

    #[test]
    fn an_odd_length_of_audio_keeps_the_chunks_after_it_readable() {
        let chunk = b"cue \x04\0\0\0\0\0\0\0";
        let format = WavFormat::Pcm24;
        let mut wav = WavWriter::<_, 1>::new(Vec::new(), spec(format, 3), chunk).unwrap();
        for level in [0.25, -0.5, 0.75] {
            wav.write_frame([level]).unwrap();
        }
        let bytes = wav.finish().unwrap();
        assert_eq!(bytes.len() % 2, 0);
        assert!(bytes.ends_with(chunk));
        let riff_bytes = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(riff_bytes as usize, bytes.len() - 8);
        let sample =
            decode_sample_bytes(&bytes, "s".into(), "s.wav".into(), "s.wav".into()).unwrap();
        assert_eq!(sample.frames, 3);
        assert!((sample.left[2] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn a_wav_is_refused_when_it_cannot_say_how_long_it_is() {
        let start = |frames| {
            let spec = WavSpec {
                frames,
                ..spec(WavFormat::Float32, 1)
            };
            WavWriter::<_, 2>::new(std::io::sink(), spec, &[]).map(drop)
        };
        assert!(start(0).is_err());
        assert!(start(536_000_000).is_ok());
        let too_long = start(537_000_000).unwrap_err().to_string();
        assert!(too_long.contains("4 GiB"), "{too_long}");
        assert!(start(u64::MAX).is_err());

        let frames = spec(WavFormat::Pcm24, 2);
        let mut short = WavWriter::<_, 1>::new(Vec::new(), frames, &[]).unwrap();
        short.write_frame([0.0]).unwrap();
        assert!(short.finish().is_err());
        let mut long = WavWriter::<_, 1>::new(Vec::new(), frames, &[]).unwrap();
        long.write_frame([0.0]).unwrap();
        long.write_frame([0.0]).unwrap();
        assert!(long.write_frame([0.0]).is_err());
    }
}
