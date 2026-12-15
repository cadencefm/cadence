//! A high cut: the low-pass a setting asks for, and nothing at the top of its range.
//!
//! A drive's tone, a delay's repeats and a chorus's voices each have one. It is a
//! setting in hertz whose highest value asks for no filter at all, so a stage with its
//! high cut open passes what it is given, sample for sample.

use crate::biquad::TptOnePoleLpf;
use crate::bounds::{at_end_stop, End};
use crate::finite::sanitize_clamp;
use crate::rate::{
    clamp_freq_hz, control_stride_last_tick, control_stride_mask, sanitize_sample_rate,
};
use crate::smooth::{one_pole_coeff_ms, LogSmoother, GLIDE_MS};
use std::ops::RangeInclusive;

/// How often the low-pass is retuned while its cutoff glides, in hertz.
const RETUNE_HZ: f64 = 6_000.0;

/// A one-pole low-pass whose cutoff glides to where it is set, and which is out of the
/// path while its setting stands at the top of its range.
///
/// The low-pass always runs, so it has followed the sound by the time it is wanted: as
/// the setting leaves the top it is in the path at once, giving what it would have given
/// had it never left, and it leaves the path once the setting has glided to the top.
/// Nothing is allocated.
#[derive(Clone, Copy, Debug)]
pub struct HighCut {
    sample_rate: f64,
    range: [f32; 2],
    /// The setting, as it glides to where it is set.
    setting: LogSmoother,
    glide: f64,
    lpf: TptOnePoleLpf,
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

    /// Whether its setting stands at the top of its range, which takes it out of the
    /// path.
    #[inline]
    fn is_out_of_path(&self) -> bool {
        let [low, top] = self.range;
        at_end_stop(&(low..=top), End::Top, self.setting.current())
    }

    /// Sets it at once.
    pub fn snap(&mut self, hz: f32) {
        self.setting.snap(self.asked(hz));
        self.retune();
    }

    /// Sets where it glides to.
    pub fn set_target(&mut self, hz: f32) {
        self.setting.set_target(self.asked(hz));
    }

    /// Ends a glide where it was going, and keeps the sound it holds.
    pub fn settle(&mut self) {
        self.setting.snap_to_target();
        self.retune();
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

    /// Whether the low-pass holds nothing that would still be heard: out of the path,
    /// what it holds is not heard.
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
        let cut = self.lpf.process_stereo(input);
        if self.is_out_of_path() {
            input
        } else {
            cut
        }
    }

    /// Moves its glides on by `frames` of silence, as that many calls to
    /// [`Self::process_stereo`] with nothing to hear would.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        if frames == 0 {
            return;
        }
        match control_stride_last_tick(self.tick, self.stride, frames) {
            Some(last) => {
                self.setting.advance_silent(self.glide, last + 1);
                self.retune();
                self.setting.advance_silent(self.glide, frames - 1 - last);
            }
            None => self.setting.advance_silent(self.glide, frames),
        }
        self.tick = self.tick.wrapping_add(frames as u32) & self.stride;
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
    fn coming_into_the_path_or_leaving_it_is_heard_as_nothing_but_the_setting() {
        // Against a high cut whose range goes on past 20 kHz, so it never leaves the
        // path: from the frame the setting leaves the top the two are the same to the
        // bit, and while it stands there what comes in goes out.
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let top = *RANGE.end();
            let mut leaves = HighCut::new(sr, RANGE, top);
            let mut stays = HighCut::new(sr, *RANGE.start()..=40_000.0, top);
            let x = |n: usize| {
                let t = n as f64 / sr;
                let x = 0.5 * (TAU * 55.0 * t).sin() + 0.3 * (TAU * 9_000.0 * t).sin();
                [x, -x]
            };
            let (mut was_out, mut came_back) = (true, false);
            for n in 0..(sr * 0.6) as usize {
                match n * 10 / sr as usize {
                    1 => {
                        leaves.set_target(1_000.0);
                        stays.set_target(1_000.0);
                    }
                    2 => {
                        leaves.snap(600.0);
                        stays.snap(600.0);
                    }
                    3 => {
                        leaves.set_target(top);
                        stays.set_target(top);
                    }
                    _ => {}
                }
                let (heard, kept) = (leaves.process_stereo(x(n)), stays.process_stereo(x(n)));
                if leaves.is_out_of_path() {
                    assert_eq!(heard, x(n), "at {sr}, frame {n}");
                    came_back |= !was_out;
                } else {
                    assert_eq!(
                        heard.map(f64::to_bits),
                        kept.map(f64::to_bits),
                        "at {sr}, {n}"
                    );
                }
                was_out = leaves.is_out_of_path();
            }
            assert!(came_back, "it went back out of the path at {sr}");
        }
    }

    #[test]
    fn going_to_the_top_and_back_glides_without_a_step() {
        let mut high_cut = HighCut::new(48_000.0, RANGE, 1_000.0);
        // A steady level, which a low-pass passes once it has settled: any step after
        // that is the fade's own.
        let level = |high_cut: &mut HighCut| high_cut.process_stereo([0.5, 0.5])[0];
        let mut last = 0.0;
        for _ in 0..4_800 {
            last = level(&mut high_cut);
        }
        let mut largest = 0.0_f64;
        for to in [*RANGE.end(), 1_000.0] {
            high_cut.set_target(to);
            for _ in 0..4_800 {
                let out = level(&mut high_cut);
                largest = largest.max((out - last).abs());
                last = out;
            }
        }
        assert!(largest < 1e-3, "a step of {largest}");
        assert!((high_cut.hz() - 1_000.0).abs() < 1.0);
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
