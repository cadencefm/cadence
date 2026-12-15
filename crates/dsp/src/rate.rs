//! The sample rate, and the slower rates work is done at beneath it.

use crate::finite::sanitize_clamp;

/// Maximum event-free audio processing sub-block length in sample frames.
///
/// Matches Apple Silicon L1D cache locality (~128 KiB) and control-rate granularity
/// (`~1.33 ms` at `48 kHz`) with zero added latency.
pub const AUDIO_SUB_BLOCK_FRAMES: usize = 64;

/// Maximum safe discrete-time filter/oscillator frequency ratio relative to sample rate (`0.45 * sr`).
pub const NYQUIST_SAFE_RATIO: f64 = 0.45;

/// Clamp a sample rate to a sane finite range (`1_000..=384_000 Hz`, defaulting to `48_000 Hz`).
#[inline]
pub fn sanitize_sample_rate(sample_rate: f64) -> f64 {
    if sample_rate.is_finite() {
        sample_rate.clamp(1_000.0, 384_000.0)
    } else {
        48_000.0
    }
}

/// Sanitize and clamp a frequency in Hz into `[min_hz, sample_rate * NYQUIST_SAFE_RATIO]`,
/// replacing non-finite inputs with `fallback_hz` clamped to the same safe range.
#[inline]
pub fn clamp_freq_hz(freq_hz: f64, min_hz: f64, sample_rate: f64, fallback_hz: f64) -> f64 {
    let sr = sanitize_sample_rate(sample_rate);
    let lo = if min_hz.is_finite() {
        min_hz.max(0.0)
    } else {
        0.0
    };
    let hi = (sr * NYQUIST_SAFE_RATIO).max(lo);
    sanitize_clamp(freq_hz, lo, hi, fallback_hz)
}

/// Compute a power-of-two bitmask (`stride - 1`, where `stride >= 1`) targeting a
/// sample-rate-invariant control update cadence of `target_hz` Hz.
///
/// Use as `counter = (counter.wrapping_add(1)) & mask` so `counter == 0` ticks every
/// `mask + 1` frames (`44.1 / 48 kHz` keep exact base strides; `96 / 192 / 384 kHz` scale by `2×` per octave).
#[inline]
pub fn control_stride_mask(sample_rate: f64, target_hz: f64) -> u32 {
    let sr = sanitize_sample_rate(sample_rate);
    let hz = sanitize_clamp(target_hz, 1.0, sr, 1_000.0);
    let exp = (sr / hz).max(1.0).log2().round().clamp(0.0, 16.0) as u32;
    (1u32 << exp) - 1
}

/// Return the zero-based offset of the last frame in `0..frames` where a
/// control-rate counter starting at `ctrl_count` hits `0` under `ctrl_mask`
/// (`(ctrl_count + offset) & ctrl_mask == 0`), or `None` if no tick occurs.
#[inline]
pub fn control_stride_last_tick(ctrl_count: u32, ctrl_mask: u32, frames: usize) -> Option<usize> {
    if frames == 0 {
        return None;
    }
    let mask = ctrl_mask as usize;
    let c0 = (ctrl_count as usize) & mask;
    let first_tick = if c0 == 0 { 0 } else { (mask + 1) - c0 };
    if first_tick >= frames {
        None
    } else {
        let last = frames - 1;
        Some(last - (c0.wrapping_add(last) & mask))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frequency_is_held_between_its_floor_and_what_the_rate_can_carry() {
        assert_eq!(
            clamp_freq_hz(50_000.0, 20.0, 48_000.0, 1_000.0),
            48_000.0 * NYQUIST_SAFE_RATIO
        );
        assert_eq!(clamp_freq_hz(f64::NAN, 20.0, 48_000.0, 1_000.0), 1_000.0);
        assert_eq!(clamp_freq_hz(5.0, 20.0, 48_000.0, 1_000.0), 20.0);
    }

    #[test]
    fn slower_work_keeps_its_pace_when_the_rate_doubles() {
        assert_eq!(control_stride_mask(44_100.0, 750.0), 63);
        assert_eq!(control_stride_mask(48_000.0, 750.0), 63);
        assert_eq!(control_stride_mask(96_000.0, 750.0), 127);
        assert_eq!(control_stride_mask(192_000.0, 750.0), 255);
        assert_eq!(control_stride_mask(48_000.0, 3_000.0), 15);
        assert_eq!(control_stride_mask(192_000.0, 3_000.0), 63);
        assert_eq!(control_stride_mask(48_000.0, 12_000.0), 3);
        assert_eq!(control_stride_mask(192_000.0, 12_000.0), 15);
    }
}
