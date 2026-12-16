//! Stereo quadrature-LFO [`Chorus`] insert processor.
//!
//! Uses a true `(1.0 - mix) * dry + mix * wet` crossfade, smoothed `rate` /
//! `depth` / `width` / `mix`, cubic Hermite delay interpolation, a
//! [`HighCut`] on its voices that is none unless it is set, and click-free
//! bypass crossfade.

use crate::bounds;
use crate::delay::DelayLine;
use crate::fade::{BypassFader, BypassStep, DRAIN_MARGIN_FRAMES, TAIL_SILENCE_FLOOR};
use crate::finite::{sanitize_clamp, sanitize_frame, sanitize_sample, sanitize_unit};
use crate::float::Float;
use crate::gain::mix_stereo;
use crate::high_cut::HighCut;
use crate::osc::phase_wrap;
use crate::rate::sanitize_sample_rate;
use crate::smooth::{Pace, Smoother, GLIDE_MS};
use std::f64::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChorusPatch {
    pub rate_hz: f32,
    pub depth: f32,
    pub width: f32,
    /// The high cut its moving voices pass through, in hertz. At the top of
    /// [`bounds::HIGH_CUT_HZ`] there is none.
    pub high_cut_hz: f32,
    pub mix: f32,
}

impl ChorusPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        rate_hz: 0.55,
        depth: 0.45,
        width: 0.85,
        high_cut_hz: *bounds::HIGH_CUT_HZ.end(),
        mix: 0.40,
    };
}

impl Default for ChorusPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

const MAX_CHORUS_SECONDS: f64 = 0.064;

/// The longest the chorus reads back, in seconds, with room: its second voice at the
/// far end of its widest sweep is about 14.6 ms back.
const DRAIN_SECONDS: f64 = 0.017;

/// Evaluate primary stereo quadrature LFO channels `(L, R)` at normalized cycle `phase_cycles`
/// and stereo spread `width ∈ [0.0, 1.0]` (0° mono -> 90° quadrature wide).
///
/// Single source of truth shared between [`QuadratureLfo`] DSP and UI chorus visualizers.
#[inline]
pub fn eval_quadrature(phase_cycles: f64, width: f64) -> [f64; 2] {
    let a = sanitize_sample(phase_cycles) * TAU;
    let spread = sanitize_unit(width) * FRAC_PI_2;
    [a.sin(), (a + spread).sin()]
}

/// Dual-voice stereo quadrature LFO oscillator (`phase ∈ [0, 1)`).
///
/// Its rate is the chorus's, held to [`bounds::RATE_HZ`]: one past either end is that
/// end, and one that is not a number is the slowest.
#[derive(Clone, Copy, Debug)]
pub struct QuadratureLfo {
    sample_rate: f64,
    phase: f64,
}

impl QuadratureLfo {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate: sanitize_sample_rate(sample_rate),
            phase: 0.0,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.phase = 0.0;
    }

    #[inline]
    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// How far through a cycle it moves in a frame at `rate_hz`.
    #[inline]
    fn cycles_per_frame(&self, rate_hz: f64) -> f64 {
        let (slowest, fastest) = bounds::RATE_HZ.into_inner();
        let (slowest, fastest) = (f64::from(slowest), f64::from(fastest));
        sanitize_clamp(rate_hz, slowest, fastest, slowest) / self.sample_rate
    }

    /// Advance by one sample and return `(voice1_lr, voice2_lr)` in `[-1.0, 1.0]`.
    #[inline]
    pub fn next(&mut self, rate_hz: f64, width: f64) -> ([f64; 2], [f64; 2]) {
        let v1 = eval_quadrature(self.phase, width);
        let v2 = [-v1[0], -v1[1]];
        self.phase = phase_wrap(self.phase + self.cycles_per_frame(rate_hz));
        (v1, v2)
    }

    /// Advance LFO phase by `frames` samples in O(1) while the chorus is sleeping on silence.
    #[inline]
    pub fn advance_frames(&mut self, frames: usize, rate_hz: f64) {
        self.phase = phase_wrap(self.phase + self.cycles_per_frame(rate_hz) * frames as f64);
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
    high_cut: HighCut,
    last_patch: ChorusPatch,
    last_pace: Pace,
    drain_frames: u32,
    tail_silent_frames: u32,
    tail_quiet: bool,
    has_processed: bool,
}

impl Chorus {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let cap = ((sr * MAX_CHORUS_SECONDS).ceil() as usize).max(256);
        let drain_frames = ((sr * DRAIN_SECONDS).ceil() as u32).saturating_add(DRAIN_MARGIN_FRAMES);
        let default = ChorusPatch::default();
        let mut ch = Self {
            sample_rate: sr,
            line: DelayLine::new(cap),
            lfo: QuadratureLfo::new(sr),
            rate_hz: Smoother::new(f64::from(default.rate_hz), GLIDE_MS, sr),
            depth: Smoother::new(f64::from(default.depth), GLIDE_MS, sr),
            width: Smoother::new(f64::from(default.width), GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            high_cut: HighCut::new(sr, bounds::HIGH_CUT_HZ, default.high_cut_hz),
            last_patch: default,
            last_pace: Pace::Glide,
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
        self.high_cut.reset();
        self.rate_hz.snap(self.rate_hz.target());
        self.depth.snap(self.depth.target());
        self.width.snap(self.width.target());
        self.mix.snap(self.mix.target());
        self.bypass.reset();
        self.tail_silent_frames = 0;
        self.tail_quiet = true;
        self.last_pace = Pace::Glide;
        self.has_processed = false;
    }

    /// Update parameters, gliding continuous parameters over [`GLIDE_MS`].
    pub fn set_parameters(&mut self, patch: ChorusPatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Snap all parameters directly to `patch` and mark initialized so subsequent
    /// paced updates ramp or glide from these settings.
    pub fn snap_parameters(&mut self, patch: ChorusPatch) {
        self.apply_parameters(patch, Pace::Glide, true);
    }

    /// Update parameters at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    pub fn set_parameters_paced(&mut self, patch: ChorusPatch, pace: Pace) {
        self.apply_parameters(patch, pace, false);
    }

    fn apply_parameters(&mut self, patch: ChorusPatch, pace: Pace, force_snap: bool) {
        let def = ChorusPatch::default();
        let (rate_lo, rate_hi) = bounds::RATE_HZ.into_inner();
        let (depth_lo, depth_hi) = bounds::DEPTH.into_inner();
        let (width_lo, width_hi) = bounds::WIDTH.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let rate = sanitize_clamp(
            f64::from(patch.rate_hz),
            f64::from(rate_lo),
            f64::from(rate_hi),
            f64::from(def.rate_hz),
        );
        let depth = sanitize_clamp(
            f64::from(patch.depth),
            f64::from(depth_lo),
            f64::from(depth_hi),
            f64::from(def.depth),
        );
        let width = sanitize_clamp(
            f64::from(patch.width),
            f64::from(width_lo),
            f64::from(width_hi),
            f64::from(def.width),
        );
        let mix = sanitize_clamp(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let (cut_lo, cut_hi) = bounds::HIGH_CUT_HZ.into_inner();
        let high_cut = sanitize_clamp(patch.high_cut_hz, cut_lo, cut_hi, def.high_cut_hz);
        let sanitized = ChorusPatch {
            rate_hz: rate as f32,
            depth: depth as f32,
            width: width as f32,
            high_cut_hz: high_cut,
            mix: mix as f32,
        };
        if !force_snap
            && self.has_processed
            && sanitized == self.last_patch
            && (matches!(pace, Pace::Ramp(_)) || self.last_pace == Pace::Glide)
        {
            return;
        }
        self.last_patch = sanitized;
        self.last_pace = if force_snap || !self.has_processed {
            Pace::Glide
        } else {
            pace
        };
        if force_snap || !self.has_processed {
            self.rate_hz.snap(rate);
            self.depth.snap(depth);
            self.width.snap(width);
            self.high_cut.snap(high_cut);
            self.mix.snap(mix);
            if force_snap {
                self.has_processed = true;
            }
        } else {
            self.rate_hz.aim(rate, pace);
            self.depth.aim(depth, pace);
            self.width.aim(width, pace);
            self.high_cut.aim(high_cut, pace);
            self.mix.aim(mix, pace);
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        self.depth.advance_silent(frames);
        self.width.advance_silent(frames);
        self.high_cut.advance_silent(frames);
        self.mix.advance_silent(frames);
        if bypassed {
            self.rate_hz.advance_silent(frames);
        } else if self.rate_hz.is_settled() && self.rate_hz.current() == self.rate_hz.target() {
            self.lfo.advance_frames(frames, self.rate_hz.current());
        } else {
            for i in 0..frames {
                let rate = self.rate_hz.next();
                self.lfo.advance_frames(1, rate);
                if self.rate_hz.is_settled() && self.rate_hz.current() == self.rate_hz.target() {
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
                self.high_cut.clear();
                self.tail_silent_frames = 0;
                self.tail_quiet = true;
                self.bypass.mark_idle();
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::Active(w) => w,
        };

        let floor = f32::of(TAIL_SILENCE_FLOOR);
        let dry_silent = dry[0].abs() < floor && dry[1].abs() < floor;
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
        let toned = self.high_cut.process_stereo([wet_l, wet_r]);
        if !self.tail_quiet && dry_silent {
            if toned[0].abs() < TAIL_SILENCE_FLOOR
                && toned[1].abs() < TAIL_SILENCE_FLOOR
                && self.high_cut.quiet()
            {
                self.tail_silent_frames = self.tail_silent_frames.saturating_add(1);
                if self.tail_silent_frames >= self.drain_frames {
                    self.line.reset();
                    self.high_cut.clear();
                    self.tail_silent_frames = 0;
                    self.tail_quiet = true;
                }
            } else {
                self.tail_silent_frames = 0;
            }
        }

        // True (1 - mix) * dry + mix * wet law (zero dry bleed at 100% wet, flat bass at 50% mix!).
        let out = mix_stereo(
            [f64::from(dry[0]), f64::from(dry[1])],
            toned,
            mix * bypass_w,
        );
        [out[0] as f32, out[1] as f32]
    }
}

impl crate::effect::StereoEffect for Chorus {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Chorus::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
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
    use crate::biquad::TptOnePoleLpf;

    /// All wet, with no high cut.
    fn swept(rate_hz: f32, depth: f32, width: f32) -> ChorusPatch {
        ChorusPatch {
            rate_hz,
            depth,
            width,
            high_cut_hz: 20_000.0,
            mix: 1.0,
        }
    }

    /// How far back, in frames, the chorus reads on average in each channel, frame by
    /// frame, set to `first` and then, from frame `at`, to `then`: heard from what it
    /// makes of a rising line, where a cubic reading of a straight line is the line, so
    /// each frame heard is the line where it was read.
    fn reads(first: ChorusPatch, then: ChorusPatch, at: usize, frames: usize) -> Vec<[f64; 2]> {
        const SLOPE: f64 = 1e-5;
        let mut chorus = Chorus::new(48_000.0);
        chorus.set_parameters(first);
        (0..frames)
            .map(|n| {
                if n == at {
                    chorus.set_parameters(then);
                }
                let line = (SLOPE * n as f64) as f32;
                let heard = chorus.process([line; 2], false);
                heard.map(|y| n as f64 - f64::from(y) / SLOPE)
            })
            .collect()
    }

    /// Where a sweep is, in radians: from the reads of a sweep at full width, where the
    /// right is a quarter of a cycle on from the left, about the reads of none.
    fn angle(swept: [f64; 2], centre: [f64; 2]) -> f64 {
        (swept[0] - centre[0]).atan2(swept[1] - centre[1])
    }

    /// The frame of a step, and the last frame of the time constant of a glide from
    /// it, four milliseconds at 48 kHz on.
    const STEP: usize = 1_900;
    const GLIDED: usize = STEP + 192 - 1;

    #[test]
    fn a_chorus_depth_glides_in_the_one_glide_time() {
        // A quarter of a cycle into a fast sweep, where the left reads furthest back.
        let none = reads(swept(6.0, 0.0, 1.0), swept(6.0, 0.0, 1.0), STEP, GLIDED + 1);
        let full = reads(swept(6.0, 1.0, 1.0), swept(6.0, 1.0, 1.0), STEP, GLIDED + 1);
        let step = reads(swept(6.0, 0.2, 1.0), swept(6.0, 1.0, 1.0), STEP, GLIDED + 1);
        let swing = |reads: &[[f64; 2]]| reads[GLIDED][0] - none[GLIDED][0];
        let depth = swing(&step) / swing(&full);
        let left = (depth - 1.0) / (0.2 - 1.0);
        assert!((left - (-1.0_f64).exp()).abs() < 5e-3, "{left}");
    }

    #[test]
    fn a_chorus_width_glides_in_the_one_glide_time() {
        // At the start of a slow sweep: the right is as far on from the left as the
        // width spreads them.
        let patch = |width| swept(0.05, 1.0, width);
        let at = |first, then| reads(patch(first), patch(then), STEP, GLIDED + 1)[GLIDED];
        let centre = reads(
            swept(0.05, 0.0, 1.0),
            swept(0.05, 0.0, 1.0),
            STEP,
            GLIDED + 1,
        );
        let centre = centre[GLIDED];
        let full = at(1.0, 1.0);
        let (radius, left_angle) = (
            (full[0] - centre[0]).hypot(full[1] - centre[1]),
            angle(full, centre),
        );
        let spread = |reads: [f64; 2]| ((reads[1] - centre[1]) / radius).asin() - left_angle;
        let (start, end) = (spread(at(0.0, 0.0)), spread(at(0.5, 0.5)));
        assert!((end - start - std::f64::consts::FRAC_PI_4).abs() < 1e-3);
        let left = (spread(at(0.0, 0.5)) - end) / (start - end);
        assert!((left - (-1.0_f64).exp()).abs() < 5e-3, "{left}");
    }

    #[test]
    fn a_chorus_rate_glides_in_the_one_glide_time() {
        // A fast sweep slowed: how much further it gets than the slow one would have,
        // after a time constant, against how much further it gets in all.
        let frames = STEP + 2_400;
        let centre = reads(swept(6.0, 0.0, 1.0), swept(6.0, 0.0, 1.0), STEP, frames);
        let heard = reads(swept(6.0, 1.0, 1.0), swept(0.05, 1.0, 1.0), STEP, frames);
        let at = |n: usize| angle(heard[n], centre[n]);
        let slow = (at(frames - 1) - at(frames - 401)) / 400.0;
        let further = |n: usize| at(n) - at(STEP - 1) - (n + 1 - STEP) as f64 * slow;
        let left = 1.0 - further(GLIDED) / further(frames - 1);
        assert!((left - (-1.0_f64).exp()).abs() < 5e-3, "{left}");
    }

    #[test]
    fn a_chorus_hearing_either_channel_alone_is_not_quiet() {
        for heard in [[0.0, 1.0], [1.0, 0.0]] {
            let mut chorus = Chorus::new(48_000.0);
            chorus.set_parameters(ChorusPatch::default());
            for n in 0..4_800 {
                let x = (n as f32 * 0.05).sin() * 0.5;
                chorus.process([x * heard[0], x * heard[1]], false);
            }
            assert!(
                !crate::effect::StereoEffect::is_quiet(&chorus, false),
                "{heard:?}"
            );
        }
    }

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
                ..ChorusPatch::default()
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
                    ..ChorusPatch::default()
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
                let gain_db = crate::level::lin_to_db((out_sq / in_sq).sqrt());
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
            ..ChorusPatch::default()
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
                ..ChorusPatch::default()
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
                ..ChorusPatch::default()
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
                    assert_eq!(v1, expected_v1);
                    assert_eq!(v2, [-v1[0], -v1[1]]);
                    assert!(
                        (v2[0] - expected_v2[0]).abs() < 1e-14
                            && (v2[1] - expected_v2[1]).abs() < 1e-14,
                        "sr={sr} width={width}: v2={v2:?} vs expected={expected_v2:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_voices_keep_their_top_unless_the_high_cut_is_set() {
        let sr = 48_000.0;
        // The power of a 10 kHz tone heard through the voices alone, held still.
        let heard = |high_cut_hz: f32| {
            let mut chorus = Chorus::new(sr);
            chorus.set_parameters(ChorusPatch {
                depth: 0.0,
                high_cut_hz,
                mix: 1.0,
                ..ChorusPatch::default()
            });
            let mut power = 0.0_f64;
            for n in 0..9_600 {
                let turn = TAU * 10_000.0 * f64::from(n) / sr;
                let x = (turn.sin() * 0.5) as f32;
                let out = chorus.process([x, x], false);
                if n >= 4_800 {
                    power += f64::from(out[0]) * f64::from(out[0]);
                }
            }
            power
        };
        // Set to 2 kHz, the high cut is all there is between the two: what a one-pole
        // low-pass there takes off.
        let left = heard(2_000.0) / heard(*bounds::HIGH_CUT_HZ.end());
        let law = TptOnePoleLpf::magnitude(2_000.0, 10_000.0, sr).powi(2);
        assert!((left / law - 1.0).abs() < 0.02, "{left} against {law}");
    }

    #[test]
    fn a_width_or_a_rate_past_its_range_is_the_end_of_it() {
        for phase in [0.0, 0.1, 0.37, 0.9] {
            assert_eq!(
                eval_quadrature(phase, f64::INFINITY),
                eval_quadrature(phase, 1.0)
            );
            assert_eq!(
                eval_quadrature(phase, f64::NEG_INFINITY),
                eval_quadrature(phase, 0.0)
            );
            assert_eq!(
                eval_quadrature(phase, f64::NAN),
                eval_quadrature(phase, 0.0)
            );
        }
        // What two sweeps give a hundred frames on, each run at its own rate.
        let after = |rate: f64| {
            let mut heard = QuadratureLfo::new(48_000.0);
            let mut slept = QuadratureLfo::new(48_000.0);
            for _ in 0..100 {
                heard.next(rate, 1.0);
            }
            slept.advance_frames(100, rate);
            (heard.next(0.0, 1.0), slept.next(0.0, 1.0))
        };
        // Past the chorus's fastest, 6 Hz, is its fastest, and under its slowest,
        // 0.05 Hz, is its slowest.
        assert_eq!(after(f64::INFINITY), after(6.0));
        assert_eq!(after(40.0), after(6.0));
        assert_ne!(after(5.9), after(6.0));
        assert_eq!(after(f64::NEG_INFINITY), after(0.05));
        assert_eq!(after(0.0), after(0.05));
        assert_eq!(after(f64::NAN), after(0.05));
        assert_ne!(after(0.06), after(0.05));
    }
}
