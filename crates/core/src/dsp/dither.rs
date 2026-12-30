//! Triangular dither for 16-bit files.
use super::{mix_seed, sanitize_sample, XorShift32};

/// Rounds to 16-bit after adding triangular noise of up to one step either way. A fade then sinks
/// into a steady, faint hiss instead of turning gritty and dropping out below half a step
/// (−96 dBFS). The noise repeats for the same `stream`, so rendering a song again gives the same
/// file.
#[derive(Clone, Debug)]
pub struct Dither(XorShift32);

impl Dither {
    /// Signals that will be mixed together need different streams. The same noise in each would
    /// add up like one louder signal.
    pub fn new(stream: u32) -> Self {
        const SEED: u32 = 0x1656_67b1;
        Self(XorShift32::new(mix_seed(SEED, stream)))
    }

    #[inline]
    pub fn quantize_pcm_i16(&mut self, sample: f32) -> i16 {
        let full_scale = f64::from(i16::MAX);
        let noise = 0.5 * (self.0.next_bipolar_f64() + self.0.next_bipolar_f64());
        (f64::from(sanitize_sample(sample)) * full_scale + noise)
            .round()
            .clamp(-full_scale, full_scale) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(values: impl Iterator<Item = f64> + Clone) -> f64 {
        let count = values.clone().count() as f64;
        (values.map(|value| value * value).sum::<f64>() / count).sqrt()
    }

    /// The error in 16-bit steps for a steady level given in steps.
    fn errors(level: f64, stream: u32) -> Vec<f64> {
        let mut dither = Dither::new(stream);
        let sample = (level / f64::from(i16::MAX)) as f32;
        (0..200_000)
            .map(|_| f64::from(dither.quantize_pcm_i16(sample)) - level)
            .collect()
    }

    #[test]
    fn a_level_between_two_steps_survives_under_the_same_noise_as_any_other() {
        for level in [0.0, 0.25, 0.5, -0.3, 1000.7] {
            let errors = errors(level, 0);
            let mean = errors.iter().sum::<f64>() / errors.len() as f64;
            assert!(mean.abs() < 0.01, "{level} reads {mean} steps off");
            let noise = rms(errors.iter().copied());
            assert!(
                (noise - 0.5).abs() < 0.01,
                "{level} has {noise} steps of noise"
            );
        }
    }

    #[test]
    fn two_streams_mixed_together_add_as_separate_noise() {
        let (a, b) = (errors(0.0, 1), errors(0.0, 2));
        let mixed = rms(a.iter().zip(&b).map(|(a, b)| a + b));
        assert!((mixed - 0.5 * 2.0_f64.sqrt()).abs() < 0.01, "{mixed}");
        assert_eq!(a, errors(0.0, 1), "the same stream repeats");
    }

    #[test]
    fn full_scale_and_faults_stay_in_range() {
        let mut dither = Dither::new(0);
        for _ in 0..1000 {
            assert!(dither.quantize_pcm_i16(2.0) == i16::MAX);
            assert!(dither.quantize_pcm_i16(-2.0) == -i16::MAX);
            assert!(dither.quantize_pcm_i16(f32::NAN).abs() <= 1);
        }
    }
}
