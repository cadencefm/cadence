//! Stereo quadrature-LFO BBD-style [`Chorus`] insert processor.
//!
//! Uses a true `(1.0 - mix) * dry + mix * wet` crossfade, smoothed `rate` /
//! `depth` / `width` / `mix`, cubic Hermite delay interpolation, [`TptOnePoleLpf`]
//! warmth with denormal flushing, and click-free bypass crossfade.

use crate::dsp::biquad::TptOnePoleLpf;
use crate::dsp::delay::DelayLine;
use crate::dsp::math::{
    mix_stereo_f64, sanitize_clamp_f64, sanitize_frame, sanitize_sample_f64, sanitize_sample_rate,
    BypassFader, BypassStep, Smoother, TAIL_SILENCE_FLOOR_F32, TAIL_SILENCE_FLOOR_F64,
};
use crate::mixer::{ChorusPatch, EffectParam};
use std::f64::consts::{FRAC_PI_2, TAU};

const MAX_CHORUS_SECONDS: f64 = 0.064;
const BBD_TONE_HZ: f64 = 8_500.0;
const LFO_MAX_RATE_HZ: f64 = 40.0;

/// Evaluate primary stereo quadrature LFO channels `(L, R)` at normalized cycle `phase_cycles`
/// and stereo spread `width ∈ [0.0, 1.0]` (0° mono -> 90° quadrature wide).
///
/// Single source of truth shared between [`QuadratureLfo`] DSP and UI chorus visualizers.
#[inline]
pub fn eval_quadrature(phase_cycles: f64, width: f64) -> [f64; 2] {
    let a = sanitize_sample_f64(phase_cycles) * TAU;
    let spread = sanitize_sample_f64(width).clamp(0.0, 1.0) * FRAC_PI_2;
    [a.sin(), (a + spread).sin()]
}

/// Resync interval mask (`256` frames) re-anchoring the 2D complex oscillator onto
/// the exact unit circle `exp(i * 2π * phase)` so amplitude and phase never drift.
const LFO_RESYNC_MASK: u32 = 0xFF;

/// Dual-voice stereo quadrature LFO oscillator (`phase ∈ [0, 1)`).
///
/// Advances via a 2D complex rotation `(cos_a, sin_a)` with cached `sin_cos(spread)`
/// and periodic 256-sample unit-circle resynchronization to `phase * TAU`, eliminating
/// per-sample transcendentals and `rem_euclid` while preventing multi-hour drift.
#[derive(Clone, Copy, Debug)]
pub struct QuadratureLfo {
    sample_rate: f64,
    phase: f64,
    cos_a: f64,
    sin_a: f64,
    cached_rate_bits: u64,
    cached_inc: f64,
    cos_d: f64,
    sin_d: f64,
    cached_width_bits: u64,
    cos_spread: f64,
    sin_spread: f64,
    sync_counter: u32,
}

impl QuadratureLfo {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate: sanitize_sample_rate(sample_rate),
            phase: 0.0,
            cos_a: 1.0,
            sin_a: 0.0,
            cached_rate_bits: 0.0_f64.to_bits(),
            cached_inc: 0.0,
            cos_d: 1.0,
            sin_d: 0.0,
            cached_width_bits: 0.0_f64.to_bits(),
            cos_spread: 1.0,
            sin_spread: 0.0,
            sync_counter: 0,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.cos_a = 1.0;
        self.sin_a = 0.0;
        self.sync_counter = 0;
    }

    #[inline]
    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// Advance by one sample and return `(voice1_lr, voice2_lr)` in `[-1.0, 1.0]`.
    #[inline]
    pub fn next(&mut self, rate_hz: f64, width: f64) -> ([f64; 2], [f64; 2]) {
        let rate_bits = rate_hz.to_bits();
        if rate_bits != self.cached_rate_bits {
            self.cached_rate_bits = rate_bits;
            let inc = sanitize_sample_f64(rate_hz).clamp(0.0, LFO_MAX_RATE_HZ) / self.sample_rate;
            self.cached_inc = inc;
            let (sin_d, cos_d) = (inc * TAU).sin_cos();
            self.sin_d = sin_d;
            self.cos_d = cos_d;
        }
        let width_bits = width.to_bits();
        if width_bits != self.cached_width_bits {
            self.cached_width_bits = width_bits;
            let spread = sanitize_sample_f64(width).clamp(0.0, 1.0) * FRAC_PI_2;
            let (sin_s, cos_s) = spread.sin_cos();
            self.sin_spread = sin_s;
            self.cos_spread = cos_s;
        }

        let v1_l = self.sin_a;
        let v1_r = self.sin_a * self.cos_spread + self.cos_a * self.sin_spread;
        let v1 = [v1_l, v1_r];
        let v2 = [-v1_l, -v1_r];

        self.phase += self.cached_inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.sync_counter = self.sync_counter.wrapping_add(1) & LFO_RESYNC_MASK;
        if self.sync_counter == 0 {
            let (s, c) = (self.phase * TAU).sin_cos();
            self.sin_a = s;
            self.cos_a = c;
        } else {
            let next_cos = self.cos_a * self.cos_d - self.sin_a * self.sin_d;
            let next_sin = self.sin_a * self.cos_d + self.cos_a * self.sin_d;
            self.cos_a = next_cos;
            self.sin_a = next_sin;
        }
        (v1, v2)
    }

    /// Advance LFO phase by `frames` samples in O(1) while the chorus is sleeping on silence.
    #[inline]
    pub fn advance_frames(&mut self, frames: usize, rate_hz: f64) {
        let inc = sanitize_sample_f64(rate_hz).clamp(0.0, LFO_MAX_RATE_HZ) / self.sample_rate;
        self.phase = (self.phase + inc * frames as f64).rem_euclid(1.0);
        let (s, c) = (self.phase * TAU).sin_cos();
        self.sin_a = s;
        self.cos_a = c;
        self.sync_counter = 0;
    }
}

/// Stereo BBD-style dual-voice quadrature chorus with cubic Hermite delay reads,
/// true `(1.0 - mix) * dry + mix * wet` law, smooth parameter slewing, and
/// click-free bypass crossfade. Pre-allocated in `new`; zero RT allocations.
pub struct Chorus {
    sample_rate: f64,
    line: DelayLine,
    lfo: QuadratureLfo,
    rate_hz: Smoother,
    depth: Smoother,
    width: Smoother,
    mix: Smoother,
    bypass: BypassFader,
    tone_lpf: TptOnePoleLpf,
    last_patch: ChorusPatch,
    drain_frames: u32,
    tail_silent_frames: u32,
    tail_quiet: bool,
    has_processed: bool,
}

impl Chorus {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let cap = ((sr * MAX_CHORUS_SECONDS).ceil() as usize).max(256);
        let drain_frames = ((sr * 0.017).ceil() as u32).saturating_add(4);
        let default = ChorusPatch::default();
        let mut ch = Self {
            sample_rate: sr,
            line: DelayLine::new(cap),
            lfo: QuadratureLfo::new(sr),
            rate_hz: Smoother::new(f64::from(default.rate_hz), 5.0, sr),
            depth: Smoother::new(f64::from(default.depth), 5.0, sr),
            width: Smoother::new(f64::from(default.width), 5.0, sr),
            mix: Smoother::new(f64::from(default.mix), 5.0, sr),
            bypass: BypassFader::new(sr),
            tone_lpf: TptOnePoleLpf::new(sr, BBD_TONE_HZ),
            last_patch: default,
            drain_frames,
            tail_silent_frames: 0,
            tail_quiet: true,
            has_processed: false,
        };
        ch.set_parameters(default);
        ch
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    pub fn reset(&mut self) {
        self.line.reset();
        self.lfo.reset();
        self.tone_lpf.reset();
        self.rate_hz.snap(self.rate_hz.target());
        self.depth.snap(self.depth.target());
        self.width.snap(self.width.target());
        self.mix.snap(self.mix.target());
        self.bypass.reset();
        self.tail_silent_frames = 0;
        self.tail_quiet = true;
        self.has_processed = false;
    }

    pub fn set_parameters(&mut self, patch: ChorusPatch) {
        let def = ChorusPatch::default();
        let (rate_lo, rate_hi) = EffectParam::Rate.range();
        let (depth_lo, depth_hi) = EffectParam::Depth.range();
        let (width_lo, width_hi) = EffectParam::Width.range();
        let (mix_lo, mix_hi) = EffectParam::Mix.range();
        let rate = sanitize_clamp_f64(
            f64::from(patch.rate_hz),
            f64::from(rate_lo),
            f64::from(rate_hi),
            f64::from(def.rate_hz),
        );
        let depth = sanitize_clamp_f64(
            f64::from(patch.depth),
            f64::from(depth_lo),
            f64::from(depth_hi),
            f64::from(def.depth),
        );
        let width = sanitize_clamp_f64(
            f64::from(patch.width),
            f64::from(width_lo),
            f64::from(width_hi),
            f64::from(def.width),
        );
        let mix = sanitize_clamp_f64(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let sanitized = ChorusPatch {
            rate_hz: rate as f32,
            depth: depth as f32,
            width: width as f32,
            mix: mix as f32,
        };
        if self.has_processed && sanitized == self.last_patch {
            return;
        }
        self.last_patch = sanitized;
        if !self.has_processed {
            self.rate_hz.snap(rate);
            self.depth.snap(depth);
            self.width.snap(width);
            self.mix.snap(mix);
        } else {
            self.rate_hz.set_target(rate);
            self.depth.set_target(depth);
            self.width.set_target(width);
            self.mix.set_target(mix);
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed);
        self.depth.advance_silent(frames);
        self.width.advance_silent(frames);
        self.mix.advance_silent(frames);
        if bypassed {
            self.rate_hz.advance_silent(frames);
        } else if self.rate_hz.current() == self.rate_hz.target() {
            self.lfo.advance_frames(frames, self.rate_hz.current());
        } else {
            for i in 0..frames {
                let rate = self.rate_hz.next();
                self.lfo.advance_frames(1, rate);
                if self.rate_hz.current() == self.rate_hz.target() {
                    let rem = frames - 1 - i;
                    if rem > 0 {
                        self.lfo.advance_frames(rem, self.rate_hz.current());
                    }
                    break;
                }
            }
        }
    }

    pub fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        self.has_processed = true;
        let dry = sanitize_frame(input);
        let bypass_w = match self.bypass.step(bypassed) {
            BypassStep::Idle => {
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::SettledBypass => {
                // O(1) validity reset prevents stale bursts when un-bypassed later.
                self.line.reset();
                self.tone_lpf.reset();
                self.tail_silent_frames = 0;
                self.tail_quiet = true;
                self.bypass.mark_idle();
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::Active(w) => w,
        };

        let dry_silent =
            dry[0].abs() < TAIL_SILENCE_FLOOR_F32 && dry[1].abs() < TAIL_SILENCE_FLOOR_F32;
        if !dry_silent {
            self.tail_quiet = false;
            self.tail_silent_frames = 0;
        }
        self.line.write(dry);
        let rate = self.rate_hz.next();
        let depth = self.depth.next();
        let width = self.width.next();
        let mix = self.mix.next();
        let (v1, v2) = self.lfo.next(rate, width);

        let base_ms = 7.5;
        let swing_ms = 5.5 * depth;
        let ms_to_samp = self.sample_rate * 0.001;

        let d_l1 = (base_ms + v1[0] * swing_ms) * ms_to_samp;
        let d_l2 = (base_ms + 3.2 + v2[0] * swing_ms * 0.7) * ms_to_samp;
        let d_r1 = (base_ms + v1[1] * swing_ms) * ms_to_samp;
        let d_r2 = (base_ms + 3.2 + v2[1] * swing_ms * 0.7) * ms_to_samp;

        let wet_l = 0.5
            * f64::from(
                self.line.read_cubic_channel(d_l1, 0) + self.line.read_cubic_channel(d_l2, 0),
            );
        let wet_r = 0.5
            * f64::from(
                self.line.read_cubic_channel(d_r1, 1) + self.line.read_cubic_channel(d_r2, 1),
            );
        let toned = self.tone_lpf.process_stereo([wet_l, wet_r]);
        if !self.tail_quiet && dry_silent {
            if toned[0].abs() < TAIL_SILENCE_FLOOR_F64
                && toned[1].abs() < TAIL_SILENCE_FLOOR_F64
                && self.tone_lpf.quiet()
            {
                self.tail_silent_frames = self.tail_silent_frames.saturating_add(1);
                if self.tail_silent_frames >= self.drain_frames {
                    self.line.reset();
                    self.tone_lpf.reset();
                    self.tail_silent_frames = 0;
                    self.tail_quiet = true;
                }
            } else {
                self.tail_silent_frames = 0;
            }
        }

        // True (1 - mix) * dry + mix * wet law (zero dry bleed at 100% wet, flat bass at 50% mix!).
        let out = mix_stereo_f64(
            [f64::from(dry[0]), f64::from(dry[1])],
            toned,
            mix * bypass_w,
        );
        [out[0] as f32, out[1] as f32]
    }
}

impl crate::dsp::StereoEffect for Chorus {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Chorus::process(self, input, bypassed)
    }

    #[inline]
    fn process_block(&mut self, buf: &mut [[f32; 2]], bypassed: bool) {
        if buf.is_empty() {
            return;
        }
        self.has_processed = true;
        if self.bypass.check_idle_bypass(bypassed) {
            self.advance_silent_frames(buf.len(), true);
            for frame in buf.iter_mut() {
                *frame = sanitize_frame(*frame);
            }
            return;
        }
        for frame in buf.iter_mut() {
            *frame = Chorus::process(self, *frame, bypassed);
        }
    }

    #[inline]
    fn reset(&mut self) {
        Chorus::reset(self);
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.tail_quiet && self.bypass.is_settled_for(bypassed)
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Chorus::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chorus_mix_100_has_zero_dry_bleed_and_mix_50_has_flat_bass() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            // 1. At mix = 1.0, an impulse at frame 0 must produce EXACTLY 0.0 at frame 0
            //    (zero dry bleed; earliest wet tap is >= 2 ms = 88+ samples away!).
            let mut ch = Chorus::new(sr);
            ch.set_parameters(ChorusPatch {
                rate_hz: 0.8,
                depth: 0.5,
                width: 1.0,
                mix: 1.0,
            });
            let first = ch.process([1.0, 1.0], false);
            assert!(
                first[0].abs() < 1e-6 && first[1].abs() < 1e-6,
                "sr={sr}: mix=1.0 leaked dry signal on frame 0: {first:?}"
            );

            // 2. At mix = 0.5 and mix = 1.0, sub-bass / DC gain stays flat (~0 dB, <= +0.1 dB).
            for test_mix in [0.5_f32, 1.0_f32] {
                let mut bass_ch = Chorus::new(sr);
                bass_ch.set_parameters(ChorusPatch {
                    rate_hz: 0.3,
                    depth: 0.25,
                    width: 0.5,
                    mix: test_mix,
                });
                let warmup = (sr * 0.2) as usize;
                let measure = (sr * 0.25) as usize;
                let mut in_sq = 0.0;
                let mut out_sq = 0.0;
                for i in 0..(warmup + measure) {
                    // 10 Hz stays well below the 55 Hz comb notch of the ~9 ms chorus delay.
                    let s = (TAU * 10.0 * i as f64 / sr).sin() as f32 * 0.5;
                    let y = bass_ch.process([s, s], false);
                    assert!(y[0].is_finite() && y[1].is_finite());
                    if i >= warmup {
                        in_sq += f64::from(s) * f64::from(s);
                        out_sq += f64::from(y[0]) * f64::from(y[0]);
                    }
                }
                let gain_db = crate::dsp::lin_to_db_f64((out_sq / in_sq).sqrt());
                assert!(
                    (-1.0..=0.15).contains(&gain_db),
                    "sr={sr} mix={test_mix}: 10 Hz bass gain={gain_db:+.2} dB (expected ~0 dB)"
                );
            }
        }
    }

    #[test]
    fn chorus_widens_mono_signal_cleanly() {
        let mut ch = Chorus::new(48_000.0);
        ch.set_parameters(ChorusPatch {
            rate_hz: 1.2,
            depth: 0.7,
            width: 1.0,
            mix: 0.6,
        });
        let mut diff_energy = 0.0_f64;
        for i in 0..8000 {
            let s = (TAU * 220.0 * i as f64 / 48_000.0).sin() as f32 * 0.5;
            let out = ch.process([s, s], false);
            assert!(out[0].is_finite() && out[1].is_finite());
            if i > 1000 {
                diff_energy += f64::from(out[0] - out[1]).powi(2);
            }
        }
        assert!(diff_energy > 1.0);
    }

    #[test]
    fn chorus_bypass_idles_cleanly_without_stale_burst_and_sanitizes_nan_params() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut ch = Chorus::new(sr);
            ch.set_parameters(ChorusPatch {
                rate_hz: 1.0,
                depth: 0.6,
                width: 1.0,
                mix: 1.0,
            });
            for _ in 0..512 {
                let _ = ch.process([0.9, -0.9], false);
            }
            assert!(!ch.is_idle());

            let fade_frames = (sr * 0.03) as usize;
            for _ in 0..fade_frames {
                let _ = ch.process([0.2, -0.2], true);
            }
            assert!(ch.is_idle(), "sr={sr}: bypassed chorus must idle");
            assert_eq!(ch.process([0.4, -0.3], true), [0.4, -0.3]);
            assert!(ch.is_idle());

            // Un-bypassing with silence produces zero stale chorus burst (line was O(1) reset).
            let check_frames = (sr * 0.03) as usize;
            for _ in 0..check_frames {
                assert_eq!(ch.process([0.0, 0.0], false), [0.0, 0.0]);
            }

            // NaN parameters sanitize cleanly.
            ch.set_parameters(ChorusPatch {
                rate_hz: f32::NAN,
                depth: f32::NAN,
                width: f32::NAN,
                mix: f32::NAN,
            });
            let y = ch.process([0.5, -0.5], false);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
    }

    #[test]
    fn quadrature_lfo_voice_two_matches_exact_antiphase_across_sample_rates() {
        use std::f64::consts::PI;

        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for width in [0.0, 0.35, 0.7, 1.0] {
                let mut lfo = QuadratureLfo::new(sr);
                let spread = width * FRAC_PI_2;
                for _ in 0..512 {
                    let phase = lfo.phase();
                    let a = phase * TAU;
                    let expected_v1 = eval_quadrature(phase, width);
                    let expected_v2 = [(a + PI).sin(), (a + PI + spread).sin()];
                    let (v1, v2) = lfo.next(1.75, width);
                    assert!(
                        (v1[0] - expected_v1[0]).abs() < 1e-12
                            && (v1[1] - expected_v1[1]).abs() < 1e-12,
                        "sr={sr} width={width}: v1={v1:?} vs expected={expected_v1:?}"
                    );
                    assert_eq!(v2, [-v1[0], -v1[1]]);
                    assert!(
                        (v2[0] - expected_v2[0]).abs() < 1e-12
                            && (v2[1] - expected_v2[1]).abs() < 1e-12,
                        "sr={sr} width={width}: v2={v2:?} vs expected={expected_v2:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn quadrature_lfo_long_run_parity_zero_input_tail_and_hot_signal_invariants() {
        use crate::dsp::StereoEffect;

        // 1. 1,000,000-sample drift check across sample rates and stereo widths (< 1e-10 error).
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut lfo = QuadratureLfo::new(sr);
            let rate = 2.37;
            let width = 0.85;
            let mut max_err = 0.0_f64;
            for i in 0..1_000_000usize {
                let phase_before = lfo.phase();
                let (v1, v2) = lfo.next(rate, width);
                assert_eq!(v2, [-v1[0], -v1[1]]);
                // Check every sample in first 1024 + every 257th sample (coprime to 256 resync!)
                // + final 1024 samples so test finishes quickly in debug while testing full 1M run.
                if !(1024..998_976).contains(&i) || i % 257 == 0 {
                    let expected = eval_quadrature(phase_before, width);
                    max_err = max_err
                        .max((v1[0] - expected[0]).abs())
                        .max((v1[1] - expected[1]).abs());
                }
            }
            assert!(
                max_err < 1e-10,
                "sr={sr}: QuadratureLfo drifted over 1M samples: max_err={max_err:e}"
            );

            // Verify exact frequency invariance across sample rates: after 0.5 s at 2.0 Hz,
            // phase completes exactly 1.0 cycle (lands back near 0.0).
            let mut freq_lfo = QuadratureLfo::new(sr);
            let half_sec = (sr * 0.5).round() as usize;
            for _ in 0..half_sec {
                let _ = freq_lfo.next(2.0, 1.0);
            }
            let dist = freq_lfo.phase().min(1.0 - freq_lfo.phase());
            assert!(
                dist < 1e-4,
                "sr={sr}: 2 Hz LFO after 0.5 s phase={}",
                freq_lfo.phase()
            );

            // Verify advance_frames matches stepping sample-by-sample.
            let mut stepped = QuadratureLfo::new(sr);
            let mut jumped = QuadratureLfo::new(sr);
            for _ in 0..777 {
                let _ = stepped.next(1.5, 0.75);
            }
            jumped.advance_frames(777, 1.5);
            let (sv1, _) = stepped.next(1.5, 0.75);
            let (jv1, _) = jumped.next(1.5, 0.75);
            assert!(
                (sv1[0] - jv1[0]).abs() < 1e-10 && (sv1[1] - jv1[1]).abs() < 1e-10,
                "sr={sr}: advance_frames drifted: {sv1:?} vs {jv1:?}"
            );

            // 2. Exact zero input -> exact zero output (zero DC drift), hot +24 dB finiteness,
            //    and clean tail retirement (`is_quiet`).
            let mut ch = Chorus::new(sr);
            ch.set_parameters(ChorusPatch {
                rate_hz: 1.2,
                depth: 0.7,
                width: 1.0,
                mix: 0.5,
            });
            for _ in 0..256 {
                assert_eq!(ch.process([0.0, 0.0], false), [0.0, 0.0]);
            }
            assert!(ch.is_quiet(false));

            let hot = crate::dsp::db_to_lin(24.0);
            for i in 0..512 {
                let x = (TAU * 220.0 * i as f64 / sr).sin() as f32 * hot;
                let y = ch.process([x, -x], false);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
            assert!(!ch.is_quiet(false));
            let drain = (sr * 0.12) as usize;
            for _ in 0..drain {
                let y = ch.process([0.0, 0.0], false);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
            assert!(
                ch.is_quiet(false),
                "sr={sr}: Chorus tail must retire to quiet"
            );
        }
    }
}
