//! A high cut: the low-pass a setting asks for, and nothing at the top of its range.
//!
//! A drive's tone, a delay's repeats and a chorus's voices each have one. It is a
//! setting in hertz whose highest value asks for no filter at all, so a stage with its
//! high cut open passes what it is given, sample for sample.

use crate::biquad::TptOnePoleLpf;
use crate::bounds::{at_end_stop, End};
use crate::fade::Weight;
use crate::finite::sanitize_clamp;
use crate::gain::mix_stereo;
use crate::rate::{
    clamp_freq_hz, control_stride_last_tick, control_stride_mask, sanitize_sample_rate,
};
use crate::smooth::{one_pole_coeff_ms, LogSmoother, Pace, GLIDE_MS};
use std::ops::RangeInclusive;

/// How often the low-pass is retuned while its cutoff glides, in hertz.
const RETUNE_HZ: f64 = 6_000.0;

/// A one-pole low-pass whose cutoff glides to where it is set, and which leaves the
/// path while its setting stands at the top of its range.
///
/// The low-pass always runs so it stays warm while out of the path or fading, and
/// entering or leaving the top of the range crossfades over [`GLIDE_MS`] so the
/// transition never steps in a single sample. Nothing is allocated.
#[derive(Clone, Copy, Debug)]
pub struct HighCut {
    sample_rate: f64,
    range: [f32; 2],
    /// The setting, as it glides to where it is set.
    setting: LogSmoother,
    glide: f64,
    lpf: TptOnePoleLpf,
    /// How far the low-pass is out of the path: all the way (`1.0`) once the setting
    /// stands at the top of its range and the crossfade has settled.
    open: Weight,
    tick: u32,
    stride: u32,
    /// The cutoff the low-pass is tuned to, as bits.
    tuned: u64,
}

impl HighCut {
    /// A high cut over `range` hertz at `sample_rate`, set to `hz`.
    pub fn new(sample_rate: f64, range: RangeInclusive<f32>, hz: f32) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let (low, top) = (f64::from(*range.start()), f64::from(*range.end()));
        let mut cut = Self {
            sample_rate,
            range: [*range.start(), *range.end()],
            setting: LogSmoother::new_clamped(top, low, top),
            glide: one_pole_coeff_ms(GLIDE_MS, sample_rate),
            lpf: TptOnePoleLpf::new(sample_rate, top),
            open: Weight::new(1.0, GLIDE_MS, sample_rate),
            tick: 0,
            stride: control_stride_mask(sample_rate, RETUNE_HZ),
            tuned: 0,
        };
        cut.snap(hz);
        cut
    }

    /// The setting asked for, within its range. A setting that is not a number asks for
    /// none.
    fn asked(&self, hz: f32) -> f64 {
        let [low, top] = self.range.map(f64::from);
        sanitize_clamp(f64::from(hz), low, top, top)
    }

    /// Whether the smoothed setting currently stands at the top of its range.
    #[inline]
    fn at_top(&self) -> bool {
        let [low, top] = self.range;
        at_end_stop(&(low..=top), End::Top, self.setting.current())
    }

    /// Whether the low-pass is settled completely out of the path (dry pass-through).
    #[inline]
    fn is_out_of_path(&self) -> bool {
        self.at_top() && self.open.is_settled() && self.open.current() >= 1.0
    }

    /// Sets it at once.
    pub fn snap(&mut self, hz: f32) {
        self.setting.snap(self.asked(hz));
        self.retune();
        self.open.snap(if self.at_top() { 1.0 } else { 0.0 });
    }

    /// Sets where it glides to ([`Pace::Glide`]).
    pub fn set_target(&mut self, hz: f32) {
        self.aim(hz, Pace::Glide);
    }

    /// Sets where it moves to at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    pub fn aim(&mut self, hz: f32, pace: Pace) {
        self.setting.aim(self.asked(hz), pace);
    }

    /// Ends a glide where it was going, and keeps the sound it holds.
    pub fn settle(&mut self) {
        self.setting.snap_to_target();
        self.retune();
        self.open.snap(if self.at_top() { 1.0 } else { 0.0 });
    }

    /// Ends a glide where it was going, and forgets the sound it held.
    pub fn reset(&mut self) {
        self.settle();
        self.lpf.reset();
        self.tick = 0;
    }

    /// Forgets the sound it held, and keeps where it is set.
    pub fn clear(&mut self) {
        self.lpf.reset();
    }

    /// The cutoff it is at, in hertz: its setting, as far as the rate carries.
    pub fn hz(&self) -> f64 {
        let [low, top] = self.range.map(f64::from);
        clamp_freq_hz(self.setting.current(), low, self.sample_rate, top)
    }

    /// Whether the low-pass holds nothing that would still be heard: settled out of the
    /// path, what it holds is not heard.
    pub fn quiet(&self) -> bool {
        self.is_out_of_path() || self.lpf.quiet()
    }

    fn retune(&mut self) {
        let hz = self.hz();
        if hz.to_bits() != self.tuned {
            self.tuned = hz.to_bits();
            self.lpf.set_cutoff(self.sample_rate, hz);
        }
    }

    /// One frame through it.
    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2]) -> [f64; 2] {
        self.setting.step(self.glide);
        if self.tick == 0 {
            self.retune();
        }
        self.tick = self.tick.wrapping_add(1) & self.stride;
        self.open.set_target(if self.at_top() { 1.0 } else { 0.0 });
        let open = self.open.step();
        let cut = self.lpf.process_stereo(input);
        if open >= 1.0 {
            input
        } else if open <= 0.0 {
            cut
        } else {
            mix_stereo(cut, input, open)
        }
    }

    /// Moves its glides on by `frames` of silence, as that many calls to
    /// [`Self::process_stereo`] with nothing to hear would.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        let mut rem = frames;
        while rem > 0 {
            if self.setting.is_settled() && self.setting.current() == self.setting.target() {
                self.open.set_target(if self.at_top() { 1.0 } else { 0.0 });
                if self.open.is_settled() {
                    if control_stride_last_tick(self.tick, self.stride, rem).is_some() {
                        self.retune();
                    }
                    self.tick = self.tick.wrapping_add(rem as u32) & self.stride;
                    break;
                }
            }
            self.setting.step(self.glide);
            if self.tick == 0 {
                self.retune();
            }
            self.tick = self.tick.wrapping_add(1) & self.stride;
            self.open.set_target(if self.at_top() { 1.0 } else { 0.0 });
            self.open.step();
            rem -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RANGE: RangeInclusive<f32> = 500.0..=20_000.0;

    /// The power of a tone at `hz` after a high cut set to `cut`, against the power sent.
    fn change_db(cut: f32, hz: f64) -> f64 {
        let mut high_cut = HighCut::new(48_000.0, RANGE, cut);
        let (mut sent, mut got) = (0.0, 0.0);
        for n in 0..9_600 {
            let x = (std::f64::consts::TAU * hz * f64::from(n) / 48_000.0).sin();
            let y = high_cut.process_stereo([x, x]);
            if n >= 4_800 {
                sent += x * x;
                got += y[0] * y[0];
            }
        }
        10.0 * (got / sent).log10()
    }

    #[test]
    fn at_the_top_of_its_range_what_comes_in_goes_out() {
        let mut open = HighCut::new(48_000.0, RANGE, *RANGE.end());
        for n in 0..4_800 {
            let x = [f64::from(n).sin(), -f64::from(n).cos() * 3.0];
            assert_eq!(open.process_stereo(x), x);
        }
        // What is not a number asks for no filter either.
        let mut open = HighCut::new(48_000.0, RANGE, f32::NAN);
        assert_eq!(open.process_stereo([0.25, -0.5]), [0.25, -0.5]);
    }

    #[test]
    fn below_the_top_it_is_a_low_pass_three_decibels_down_at_its_setting() {
        for cut in [1_000.0_f32, 4_000.0, 8_000.0] {
            let at = change_db(cut, f64::from(cut));
            assert!((at + 3.01).abs() < 0.1, "{cut} Hz: {at} dB at its cutoff");
            let below = change_db(cut, f64::from(cut) / 16.0);
            assert!(below.abs() < 0.05, "{cut} Hz: {below} dB far below it");
        }
    }

    #[test]
    fn coming_into_the_path_or_leaving_it_crossfades_cleanly_and_keeps_the_filter_warm() {
        // Against a high cut whose range goes on past 20 kHz so it never leaves the
        // path: once the crossfade into the path settles, the two agree to the bit
        // because the filter stayed fed, and once settled at the top it passes dry
        // input untouched.
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let top = *RANGE.end();
            let mut leaves = HighCut::new(sr, RANGE, top);
            let mut stays = HighCut::new(sr, *RANGE.start()..=40_000.0, top);
            let x = |n: usize| {
                let t = n as f64 / sr;
                let x = 0.5 * (TAU * 55.0 * t).sin() + 0.3 * (TAU * 9_000.0 * t).sin();
                [x, -x]
            };
            let stage = (sr * 0.2) as usize;
            let (mut matched_in_path, mut reached_out_of_path) = (false, false);
            for n in 0..stage * 3 {
                if n == stage {
                    leaves.set_target(1_000.0);
                    stays.set_target(1_000.0);
                } else if n == stage * 2 {
                    leaves.set_target(top);
                    stays.set_target(top);
                }
                let (heard, kept) = (leaves.process_stereo(x(n)), stays.process_stereo(x(n)));
                if leaves.is_out_of_path() {
                    assert_eq!(heard, x(n), "at {sr}, frame {n}");
                    if n >= stage * 2 {
                        reached_out_of_path = true;
                    }
                } else if leaves.open.is_settled() && leaves.open.current() <= 0.0 {
                    assert_eq!(
                        heard.map(f64::to_bits),
                        kept.map(f64::to_bits),
                        "at {sr}, frame {n}"
                    );
                    if n >= stage && n < stage * 2 {
                        matched_in_path = true;
                    }
                }
            }
            assert!(matched_in_path, "never settled in path at {sr}");
            assert!(reached_out_of_path, "never returned out of path at {sr}");
        }
    }

    #[test]
    fn going_to_the_top_and_back_glides_without_a_step_on_ac_tones_and_white_noise() {
        // An AC high-frequency tone near the top of the range where the 1-pole filter
        // has strong attenuation and phase shift: moving to 20 kHz and back must never
        // introduce a single-sample jump beyond the continuous dry/filtered waveforms.
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let top = *RANGE.end();
            let mut cut = HighCut::new(sr, RANGE, 10_000.0);
            let mut stays = HighCut::new(sr, *RANGE.start()..=40_000.0, 10_000.0);
            let tone = |n: usize| {
                let s = (TAU * 15_000.0 * n as f64 / sr).sin();
                [s, -s]
            };
            let warm = (sr * 0.1) as usize;
            let leg = (sr * 0.25) as usize;
            let (mut prev_x, mut prev_r, mut prev_y) = (0.0_f64, 0.0_f64, 0.0_f64);
            let mut max_excess_step = 0.0_f64;
            let mut reached_dry = false;
            for n in 0..warm + leg * 2 {
                if n == warm {
                    cut.set_target(top);
                    stays.set_target(top);
                } else if n == warm + leg {
                    cut.set_target(10_000.0);
                    stays.set_target(10_000.0);
                }
                let x = tone(n);
                let y = cut.process_stereo(x)[0];
                let r = stays.process_stereo(x)[0];
                if n > warm {
                    let step_y = (y - prev_y).abs();
                    let bound = (x[0] - prev_x).abs().max((r - prev_r).abs());
                    max_excess_step = max_excess_step.max(step_y - bound);
                }
                if n == warm + leg - 1 {
                    assert_eq!(y, x[0], "sr={sr}: never settled dry at top");
                    reached_dry = true;
                }
                (prev_x, prev_r, prev_y) = (x[0], r, y);
            }
            assert!(reached_dry);
            // A 1-sample hard switch produces an excess step of ~0.48..0.61 on 15 kHz sine.
            assert!(
                max_excess_step < 0.02,
                "sr={sr}: single-sample excess step on 15 kHz sine was {max_excess_step}"
            );
            assert!((cut.hz() - 10_000.0).abs() < 1.0);

            // White noise across 10 kHz -> 20 kHz -> 10 kHz: the effective blend weight
            // (y - r) / (x - r) must move smoothly rather than jumping 0 <-> 1 in 1 frame.
            let mut cut = HighCut::new(sr, RANGE, 10_000.0);
            let mut stays = HighCut::new(sr, *RANGE.start()..=40_000.0, 10_000.0);
            let mut rng = crate::noise::XorShift32::new(42);
            let mut last: Option<(usize, f64)> = None;
            let mut max_rate = 0.0_f64;
            for n in 0..warm + leg * 2 {
                if n == warm {
                    cut.set_target(top);
                    stays.set_target(top);
                } else if n == warm + leg {
                    cut.set_target(10_000.0);
                    stays.set_target(10_000.0);
                }
                let s = rng.next_bipolar_f64();
                let x = [s, s];
                let y = cut.process_stereo(x)[0];
                let r = stays.process_stereo(x)[0];
                let span = x[0] - r;
                if n >= warm && span.abs() > 0.1 {
                    let w = (y - r) / span;
                    assert!(
                        (-1e-6..=1.0 + 1e-6).contains(&w),
                        "sr={sr} frame {n}: w={w}"
                    );
                    if let Some((prev_n, prev_w)) = last {
                        let rate = (w - prev_w).abs() / (n - prev_n) as f64;
                        max_rate = max_rate.max(rate);
                    }
                    last = Some((n, w));
                }
            }
            assert!(
                max_rate < 0.02,
                "sr={sr}: white-noise crossfade weight jumped at {max_rate}/sample"
            );
        }
    }

    #[test]
    fn a_high_cut_settled_out_of_the_path_is_quiet_even_after_audio_fed_its_filter() {
        let mut open = HighCut::new(48_000.0, RANGE, *RANGE.end());
        for _ in 0..64 {
            assert_eq!(open.process_stereo([1.0, 1.0]), [1.0, 1.0]);
        }
        assert!(
            !open.lpf.quiet(),
            "the underlying filter stayed fed while out of the path"
        );
        assert!(
            open.quiet(),
            "settled out of the path, what the filter holds is not heard"
        );

        // In the path, the same input leaves it not quiet.
        let mut active = HighCut::new(48_000.0, RANGE, 1_000.0);
        for _ in 0..64 {
            active.process_stereo([1.0, 1.0]);
        }
        assert!(!active.quiet());

        // While fading out to the top, it is not quiet until the fade has settled.
        active.set_target(*RANGE.end());
        active.process_stereo([1.0, 1.0]);
        assert!(!active.quiet());
        for _ in 0..12_000 {
            active.process_stereo([1.0, 1.0]);
        }
        assert!(active.is_out_of_path());
        assert!(active.quiet());
    }

    #[test]
    fn settled_it_is_at_once_where_it_was_going() {
        // Opened from a low cut and settled, it passes what comes in as it came.
        let mut high_cut = HighCut::new(48_000.0, RANGE, 1_000.0);
        for n in 0..480 {
            high_cut.process_stereo([f64::from(n).sin(); 2]);
        }
        high_cut.set_target(*RANGE.end());
        high_cut.settle();
        high_cut.clear();
        for n in 0..480 {
            let x = [f64::from(n).sin(), f64::from(n).cos()];
            assert_eq!(high_cut.process_stereo(x), x);
        }
        // Closed from the top and settled, it is the low pass it was set to be, whichever
        // frame it is settled on.
        let mut high_cut = HighCut::new(48_000.0, RANGE, *RANGE.end());
        let mut fresh = HighCut::new(48_000.0, RANGE, 1_000.0);
        for _ in 0..3 {
            high_cut.process_stereo([0.0; 2]);
            fresh.process_stereo([0.0; 2]);
        }
        high_cut.set_target(1_000.0);
        high_cut.settle();
        for n in 0..480 {
            let x = [f64::from(n).sin(), f64::from(n).cos()];
            let (settled, made) = (high_cut.process_stereo(x), fresh.process_stereo(x));
            assert!((settled[0] - made[0]).abs() < 1e-9, "{settled:?} {made:?}");
            assert!((settled[1] - made[1]).abs() < 1e-9, "{settled:?} {made:?}");
        }
    }

    #[test]
    fn sleeping_moves_its_glides_as_far_as_hearing_silence_does() {
        for frames in [1, 7, 13, 64, 192, 1_000] {
            let mut awake = HighCut::new(48_000.0, RANGE, 2_000.0);
            let mut asleep = awake;
            awake.set_target(12_000.0);
            asleep.set_target(12_000.0);
            for _ in 0..frames {
                awake.process_stereo([0.0; 2]);
            }
            asleep.advance_silent(frames);
            assert_eq!(awake.hz(), asleep.hz(), "{frames} frames");
            let x = [0.3, -0.2];
            assert_eq!(awake.process_stereo(x), asleep.process_stereo(x));
        }
    }
}
