//! Pure, zero-allocation stereo Lo-Fi bit-depth quantizer and sample-rate clock
//! decimator (`LoFiProcessor`) plus transfer-curve evaluation (`lofi_transfer_sample`)
//! shared by audio processing and anything that draws the transfer curve. A bit depth
//! is quantized at one width, the `f64` the processor works in, so the curve drawn is
//! what is heard, narrowed for the picture.

use crate::fade::TAIL_SILENCE_FLOOR;
use crate::finite::{sanitize_clamp, sanitize_sample};
use crate::gain::mix_stereo;
use crate::rate::sanitize_sample_rate;

/// Minimum continuous bit-depth for [`LoFiProcessor`].
pub const LOFI_MIN_BITS: f32 = 2.0;
/// Maximum continuous bit-depth for [`LoFiProcessor`].
pub const LOFI_MAX_BITS: f32 = 24.0;
/// The bit depth at or above which quantization is out of the path: within a twentieth
/// of a bit of the top of the range, where a step is finer than the top's own.
pub const LOFI_BYPASS_BITS: f64 = 23.95;
/// Minimum sample-rate hold clock frequency (Hz).
pub const LOFI_MIN_RATE_HZ: f32 = 500.0;
/// Maximum sample-rate hold clock frequency (Hz). At the top of its range the rate
/// reduction is out of the path, at any engine rate, as the bit depth is at the top of
/// its own; below it, the clock holds each sample for as long as it says.
pub const LOFI_MAX_RATE_HZ: f32 = 48_000.0;

/// Continuous mid-tread bit quantizer, at the width [`LoFiProcessor`] works in.
///
/// - `bits` is held to `LOFI_MIN_BITS..=LOFI_MAX_BITS`: a depth with no end below is the
///   fewest bits, and one with no end above or that is not a number is the top.
/// - Out of the path when `bits >= LOFI_BYPASS_BITS`.
/// - Strictly odd-symmetric (`q(-x) == -q(x)`) and zero-centered (`q(0.0) == 0.0`),
///   preventing DC offset on silent passages.
/// - Supports continuous fractional bit depths (`2.0..=24.0`) without zipper clicks.
#[inline]
pub fn lofi_quantize(x: f64, bits: f64) -> f64 {
    let x = sanitize_sample(x);
    let top = f64::from(LOFI_MAX_BITS);
    let b = sanitize_clamp(bits, f64::from(LOFI_MIN_BITS), top, top);
    if b >= LOFI_BYPASS_BITS {
        return x;
    }
    let half_levels = 2.0_f64.powf(b - 1.0);
    let q = (x * half_levels).round() / half_levels;
    if q == 0.0 {
        0.0
    } else {
        q
    }
}

/// What [`LoFiProcessor`] makes of a level `x` with its clock out of the path, for
/// drawing its transfer curve: the processor's own output, worked out at its width and
/// narrowed for the picture.
#[inline]
pub fn lofi_transfer_sample(x: f32, bits: f32, mix: f32) -> f32 {
    let dry = sanitize_sample(f64::from(x));
    let wet = lofi_quantize(dry, f64::from(bits));
    mix_stereo([dry; 2], [wet; 2], f64::from(mix))[0] as f32
}

/// Zero-allocation stereo bit-depth quantizer and phase-accumulating sample-rate
/// zero-order hold decimator.
#[derive(Clone, Copy, Debug)]
pub struct LoFiProcessor {
    sample_rate: f64,
    phase: f64,
    held: [f64; 2],
    primed: bool,
}

impl Default for LoFiProcessor {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl LoFiProcessor {
    #[inline]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate: sanitize_sample_rate(sample_rate),
            phase: 0.0,
            held: [0.0; 2],
            primed: false,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.held = [0.0; 2];
        self.primed = false;
    }

    #[inline]
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sanitize_sample_rate(sample_rate);
    }

    /// Whether the held zero-order-hold registers have settled below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.held.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR)
    }

    /// Process one stereo frame at `f64` precision.
    ///
    /// - `rate_hz` is held to `LOFI_MIN_RATE_HZ..=LOFI_MAX_RATE_HZ`, one that is not a
    ///   number being the top. The sample-rate hold is out of the path at the top, and at
    ///   or above the engine's rate.
    /// - Bit quantization is bypassed when `bits >= LOFI_BYPASS_BITS`.
    /// - `mix` blends linearly between dry input (`0.0`) and lo-fi processed output
    ///   (`1.0`), by [`mix_stereo`].
    #[inline]
    pub fn process_stereo(
        &mut self,
        input: [f64; 2],
        bits: f32,
        rate_hz: f32,
        mix: f32,
    ) -> [f64; 2] {
        let dry = [sanitize_sample(input[0]), sanitize_sample(input[1])];
        let rate_hz = sanitize_clamp(
            rate_hz,
            LOFI_MIN_RATE_HZ,
            LOFI_MAX_RATE_HZ,
            LOFI_MAX_RATE_HZ,
        );
        let rate = f64::from(rate_hz);

        let decimated = if rate_hz >= LOFI_MAX_RATE_HZ || rate >= self.sample_rate {
            self.held = dry;
            self.phase = 0.0;
            self.primed = true;
            dry
        } else {
            // A clock below the engine's rate moves on by less than a frame each frame.
            let inc = rate / self.sample_rate;
            if !self.primed {
                self.held = dry;
                self.phase = 0.0;
                self.primed = true;
            } else {
                self.phase += inc;
                if self.phase >= 1.0 {
                    self.phase -= self.phase.floor();
                    self.held = dry;
                }
            }
            self.held
        };

        let bits = f64::from(bits);
        let wet = [
            lofi_quantize(decimated[0], bits),
            lofi_quantize(decimated[1], bits),
        ];
        mix_stereo(dry, wet, f64::from(mix))
    }

    /// Process one mono sample at `f64` precision.
    #[inline]
    pub fn process_mono(&mut self, input: f64, bits: f32, rate_hz: f32, mix: f32) -> f64 {
        self.process_stereo([input, input], bits, rate_hz, mix)[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transfer_curve_is_what_the_processor_makes_of_a_level_narrowed() {
        for bits in [
            2.0_f32, 2.5, 3.0, 4.0, 7.3, 8.0, 12.0, 16.0, 23.9, 23.95, 24.0,
        ] {
            for mix in [0.0_f32, 0.1, 0.5, 0.75, 0.999_999_9, 1.0] {
                for i in -256..=256 {
                    let x = i as f32 / 211.0;
                    let mut proc = LoFiProcessor::new(48_000.0);
                    let heard = proc.process_mono(f64::from(x), bits, 48_000.0, mix) as f32;
                    assert_eq!(
                        lofi_transfer_sample(x, bits, mix).to_bits(),
                        heard.to_bits(),
                        "{bits} bits, mix {mix}, level {x}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_depth_of_twenty_three_point_nine_five_bits_or_more_is_out_of_the_path() {
        for x in [0.123_456_7, -0.987_654_3, 1e-9, 0.5] {
            assert_eq!(lofi_quantize(x, 23.95), x);
            assert_eq!(lofi_quantize(x, 24.0), x);
            assert_eq!(lofi_quantize(x, f64::INFINITY), x);
            assert_eq!(lofi_quantize(x, f64::NAN), x);
        }
        // Just under it a depth still quantizes.
        assert_ne!(lofi_quantize(0.123_456_7, 23.9), 0.123_456_7);
        // The picture agrees at the top: what comes in is what is drawn.
        assert_eq!(lofi_transfer_sample(0.123_456_7, 24.0, 1.0), 0.123_456_7);
        assert_eq!(lofi_transfer_sample(0.123_456_7, 23.95, 1.0), 0.123_456_7);
    }

    #[test]
    fn a_depth_with_no_end_below_is_the_fewest_bits() {
        for x in [0.1, 0.35, -0.6, 0.85] {
            assert_eq!(lofi_quantize(x, f64::NEG_INFINITY), lofi_quantize(x, 2.0));
            assert_eq!(lofi_quantize(x, -40.0), lofi_quantize(x, 2.0));
        }
        assert_eq!(lofi_quantize(0.35, f64::NEG_INFINITY), 0.5);
    }

    #[test]
    fn bit_quantizer_is_bypassed_at_high_bits_odd_symmetric_and_zero_dc() {
        for &x in &[-1.0, -0.73, -0.123, 0.0, 0.123, 0.73, 1.0] {
            // Bypassed at >= 23.95 bits.
            assert_eq!(lofi_quantize(x, 23.95), x);
            assert_eq!(lofi_quantize(x, 24.0), x);
            assert_eq!(lofi_quantize(x, f64::NAN), x);

            // Strictly odd-symmetric at every bit depth.
            for &bits in &[2.0, 3.5, 4.0, 8.0, 12.0, 16.0] {
                let pos = lofi_quantize(x, bits);
                let neg = lofi_quantize(-x, bits);
                assert!(
                    (pos + neg).abs() < 1e-12,
                    "bits={bits} x={x}: pos={pos} neg={neg}"
                );
            }
        }

        // Zero static DC offset at silence.
        for b in 2..=24 {
            assert_eq!(lofi_quantize(0.0, f64::from(b)), 0.0);
        }

        // 2-bit mid-tread quantizer has exact 0.5 step spacing.
        assert_eq!(lofi_quantize(0.10, 2.0), 0.0);
        assert_eq!(lofi_quantize(0.35, 2.0), 0.5);
        assert_eq!(lofi_quantize(0.85, 2.0), 1.0);
        assert_eq!(lofi_quantize(-0.35, 2.0), -0.5);

        // NaN/Inf input sanitized to 0.0.
        assert_eq!(lofi_quantize(f64::NAN, 8.0), 0.0);
        assert_eq!(lofi_quantize(f64::INFINITY, 8.0), 0.0);
    }

    #[test]
    fn processor_matches_transfer_curve_and_holds_clock_accurately_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            // 1. Full transparent bypass when bits >= 23.95 and rate_hz >= sr.
            let mut proc = LoFiProcessor::new(sr);
            assert!(proc.quiet());
            let input = [0.314_159, -0.271_828];
            let bypassed = proc.process_stereo(input, 24.0, sr as f32, 1.0);
            assert_eq!(bypassed, input);
            assert!(!proc.quiet());
            let _ = proc.process_stereo([0.0, 0.0], 24.0, sr as f32, 1.0);
            assert!(proc.quiet());

            // 2. Mix == 0.0 is always exact dry identity regardless of bits/rate.
            proc.reset();
            for i in 0..32 {
                let frame = [i as f64 * 0.02, -(i as f64) * 0.015];
                assert_eq!(proc.process_stereo(frame, 2.0, 500.0, 0.0), frame);
            }

            // 3. With rate_hz >= sr, LoFiProcessor matches lofi_transfer_sample at every rate.
            proc.reset();
            for i in -20..=20 {
                let x = i as f32 / 20.0;
                let dsp = proc.process_mono(f64::from(x), 4.0, sr as f32, 0.75) as f32;
                let ui = lofi_transfer_sample(x, 4.0, 0.75);
                assert_eq!(dsp, ui, "sr={sr} x={x}");
            }

            // 4. Phase-accumulating zero-order hold steps at exact rate_hz cadence.
            proc.reset();
            let hold_rate = sr / 8.0; // exact 8-sample hold period
            if hold_rate >= 500.0 {
                let mut transitions = 0usize;
                let mut prev = f64::NAN;
                for i in 0..80 {
                    let x = (i as f64) * 0.01;
                    let y = proc.process_mono(x, 24.0, hold_rate as f32, 1.0);
                    assert!(y.is_finite());
                    if i > 0 && (y - prev).abs() > 1e-12 {
                        transitions += 1;
                    }
                    prev = y;
                }
                assert!(
                    (9..=10).contains(&transitions),
                    "sr={sr} hold_rate={hold_rate}: expected ~9-10 hold updates in 80 samples, got {transitions}"
                );
            }
        }

        // At 96 kHz, 47_998 Hz and 47_999 Hz decimate alike: below the top of its range,
        // the clock holds each sample for as long as it says.
        let mut p_below = LoFiProcessor::new(96_000.0);
        let mut p_edge = LoFiProcessor::new(96_000.0);
        let mut diff_energy = 0.0_f64;
        for i in 0..64 {
            let x = (i as f64) * 0.01;
            let a = p_below.process_mono(x, 24.0, 47_998.0, 1.0);
            let b = p_edge.process_mono(x, 24.0, 47_999.0, 1.0);
            diff_energy += (a - b).abs();
        }
        assert!(
            diff_energy < 1e-6,
            "96 kHz clock sweep across 47_999 Hz must not jump to bypass: diff_energy={diff_energy}"
        );
    }

    #[test]
    fn a_reduced_rate_takes_a_sample_each_time_its_clock_passes_a_whole_tick() {
        // A clock of three eighths of the engine's rate, and of a quarter of it.
        for (sr, rate, ticks, per) in [
            (48_000.0, 18_000.0, 3, 8),
            (44_100.0, 11_025.0, 1, 4),
            (96_000.0, 36_000.0, 3, 8),
        ] {
            let mut proc = LoFiProcessor::new(sr);
            let mut taken = 0;
            for n in 0..4_096_usize {
                let x = n as f64 * 1e-4;
                // A frame is taken when the clock, `ticks` in `per` frames, passes a
                // whole tick, and the first frame is taken.
                if n == 0 || n * ticks / per > (n - 1) * ticks / per {
                    taken = n;
                }
                let held = proc.process_mono(x, 24.0, rate, 1.0);
                assert_eq!(held, taken as f64 * 1e-4, "{sr} at {rate}, frame {n}");
            }
        }
    }

    #[test]
    fn at_the_top_of_its_clock_the_rate_reduction_is_out_of_the_path_at_any_engine_rate() {
        let ramp = |i: usize| [i as f64 * 0.01, -(i as f64) * 0.007];
        let heard = |sample_rate: f64, rate_hz: f32| {
            let mut proc = LoFiProcessor::new(sample_rate);
            (0..64)
                .map(|i| proc.process_stereo(ramp(i), 24.0, rate_hz, 1.0))
                .collect::<Vec<_>>()
        };
        let dry = (0..64).map(ramp).collect::<Vec<_>>();
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for rate_hz in [48_000.0, f32::INFINITY, f32::NAN] {
                assert_eq!(
                    heard(sample_rate, rate_hz),
                    dry,
                    "{sample_rate} Hz, {rate_hz}"
                );
            }
        }
        // Just under the top, at an engine rate above it, the clock holds samples.
        let under = 47_999.0;
        assert_ne!(heard(96_000.0, under), dry);
        assert_eq!(heard(96_000.0, under)[1], dry[0]);
        // Past the bottom is the bottom: the slowest clock.
        assert_eq!(heard(96_000.0, f32::NEG_INFINITY), heard(96_000.0, 500.0));
    }
}
