//! The Tone control that Drive, Delay and Chorus share: a gentle low-pass that is exactly flat at
//! the top of its range.
use super::math::{
    clamp_freq_hz, control_stride_last_tick, control_stride_mask, flush_denormal_f64,
    lin_to_db_f64, one_pole_coeff_ms, sanitize_clamp_f64, sanitize_sample_rate, LogSmoother,
    TAIL_SILENCE_FLOOR_F64,
};

/// The darkest Tone, in hertz.
pub const TONE_MIN_HZ: f32 = 600.0;
/// The top of Tone, where it leaves the sound alone.
pub const TONE_MAX_HZ: f32 = super::filter::LowPassTop::Effect.hz();

const GLIDE_MS: f32 = 4.0;
const RETUNE_HZ: f64 = 6_000.0;

/// A single real pole has no transmission zero at Nyquist. This limits phase lag when a parallel
/// signal carries the same high notes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tone {
    pole: f64,
    state: [f64; 2],
}

impl Tone {
    pub(super) fn new(hz: f64, rate: f64) -> Self {
        Self {
            pole: Self::pole(hz, rate),
            state: [0.0; 2],
        }
    }

    pub(super) fn tune(&mut self, hz: f64, rate: f64) {
        self.pole = Self::pole(hz, rate);
    }

    fn pole(hz: f64, rate: f64) -> f64 {
        let rate = sanitize_sample_rate(rate);
        let cutoff = clamp_freq_hz(hz, 5.0, rate, f64::from(TONE_MAX_HZ));
        // Solve |H(fc)|² = 1/2, then open the filter continuously over
        // the top octave so the maximum setting is exactly flat.
        let b = 1.0 - (std::f64::consts::TAU * cutoff / rate).cos();
        let pole = 1.0 + b - (b * b + 2.0 * b).sqrt();
        let t = (2.0 * (1.0 - hz / f64::from(TONE_MAX_HZ))).clamp(0.0, 1.0);
        pole * t * t * (3.0 - 2.0 * t)
    }

    #[inline]
    pub(super) fn process(&mut self, signal: [f64; 2]) -> [f64; 2] {
        for (last, x) in self.state.iter_mut().zip(signal) {
            *last = flush_denormal_f64(x + self.pole * (*last - x));
        }
        self.state
    }

    pub(super) fn clear(&mut self) {
        self.state = [0.0; 2];
    }

    pub(super) fn quiet(&self) -> bool {
        self.state.iter().all(|x| x.abs() < TAIL_SILENCE_FLOOR_F64)
    }
}

/// The settled response of Tone at `hz`, for the effect editors.
pub fn tone_response_db(hz: f64, frequency: f64, rate: f64) -> f64 {
    let p = Tone::pole(hz, rate);
    let angle = std::f64::consts::TAU * frequency / sanitize_sample_rate(rate);
    lin_to_db_f64((1.0 - p) / (1.0 + p * p - 2.0 * p * angle.cos()).sqrt())
}

/// Moves a Tone setting without a zipper, and says when the filter should follow it.
#[derive(Clone, Copy, Debug)]
pub(super) struct ToneGlide {
    hz: LogSmoother,
    coeff: f64,
    count: u32,
    mask: u32,
}

impl ToneGlide {
    pub(super) fn new(hz: f32, rate: f64) -> Self {
        let (lo, hi) = (f64::from(TONE_MIN_HZ), f64::from(TONE_MAX_HZ));
        Self {
            hz: LogSmoother::new_clamped(Self::asked(hz), lo, hi),
            coeff: one_pole_coeff_ms(GLIDE_MS, rate),
            count: 0,
            mask: control_stride_mask(rate, RETUNE_HZ),
        }
    }

    fn asked(hz: f32) -> f64 {
        let (lo, hi) = (f64::from(TONE_MIN_HZ), f64::from(TONE_MAX_HZ));
        sanitize_clamp_f64(f64::from(hz), lo, hi, hi)
    }

    pub(super) fn current(&self) -> f64 {
        self.hz.current()
    }

    /// Go straight to `hz`, and return it.
    pub(super) fn snap(&mut self, hz: f32) -> f64 {
        self.hz.snap(Self::asked(hz));
        self.count = 0;
        self.current()
    }

    pub(super) fn set_target(&mut self, hz: f32) {
        self.hz.set_target(Self::asked(hz));
    }

    /// Finish the move at once, and return where it was going.
    pub(super) fn finish(&mut self) -> f64 {
        self.hz.snap_to_target();
        self.count = 0;
        self.current()
    }

    /// Advance one frame. Returns the cutoff on the frames that retune the filter.
    #[inline]
    pub(super) fn step(&mut self) -> Option<f64> {
        let hz = self.hz.step(self.coeff);
        let retune = self.count == 0;
        self.count = self.count.wrapping_add(1) & self.mask;
        retune.then_some(hz)
    }

    /// Advance through silence. Returns the last cutoff that would have retuned the filter.
    pub(super) fn advance_silent(&mut self, frames: usize) -> Option<f64> {
        let last_tick = control_stride_last_tick(self.count, self.mask, frames);
        let retuned = last_tick.map(|tick| {
            self.hz.advance_silent(self.coeff, tick + 1);
            self.current()
        });
        let rest = frames - last_tick.map_or(0, |tick| tick + 1);
        if rest > 0 {
            self.hz.advance_silent(self.coeff, rest);
        }
        self.count = self.count.wrapping_add(frames as u32) & self.mask;
        retuned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Chorus, Delay};
    use crate::mixer::{ChorusPatch, DelayMode, DelayPatch};

    /// The height of each repeat of one click. A click is all treble, so losing any lowers it.
    fn repeats(tone_hz: f32, sr: f64) -> Vec<f32> {
        let mut delay = Delay::with_max_seconds(sr, 1.0);
        delay.set_parameters(
            DelayPatch {
                mode: DelayMode::Stereo,
                steps: 1.0,
                feedback: 0.5,
                tone_hz,
                mix: 1.0,
            },
            120.0,
        );
        let gap = (sr * 0.125) as usize;
        let mut peaks = vec![0.0_f32; 4];
        for i in 0..gap * 4 + gap / 2 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let y = delay.process([x; 2], false)[0].abs();
            let n = (i + gap / 2) / gap;
            if (1..=4).contains(&n) {
                peaks[n - 1] = peaks[n - 1].max(y);
            }
        }
        peaks
    }

    #[test]
    fn delay_repeats_keep_their_treble_until_tone_is_turned_down() {
        for sr in [48_000.0, 96_000.0, 192_000.0] {
            let open = repeats(TONE_MAX_HZ, sr);
            for (n, peak) in open.iter().enumerate() {
                let exact = 0.5_f32.powi(n as i32);
                assert!((peak - exact).abs() < 1e-4, "{sr}: {open:?}");
            }
            // Turned down, the first repeat is as bright and each later one is darker.
            let dark = repeats(2_000.0, sr);
            assert!((dark[0] - 1.0).abs() < 1e-4, "{sr}: {dark:?}");
            for n in 1..4 {
                assert!(dark[n] < open[n] * 0.6, "{sr}: {dark:?}");
            }
        }
    }

    #[test]
    fn chorus_voices_follow_the_tone_the_editor_draws() {
        let level = |tone_hz: f32, frequency: f64, sr: f64| {
            let mut chorus = Chorus::new(sr);
            chorus.set_parameters(ChorusPatch {
                rate_hz: 0.05,
                depth: 0.0,
                width: 0.0,
                tone_hz,
                mix: 1.0,
            });
            let mut sum = 0.0_f64;
            for i in 0..sr as usize {
                let x = (std::f64::consts::TAU * frequency * i as f64 / sr).sin() as f32;
                let y = f64::from(chorus.process([x; 2], false)[0]);
                if i > sr as usize / 2 {
                    sum += y * y;
                }
            }
            10.0 * sum.log10()
        };
        for sr in [48_000.0, 96_000.0] {
            for tone_hz in [1_000.0, 8_500.0] {
                for frequency in [500.0, 4_100.0, 12_000.0] {
                    let heard = level(tone_hz, frequency, sr) - level(TONE_MAX_HZ, frequency, sr);
                    let shown = tone_response_db(f64::from(tone_hz), frequency, sr);
                    assert!(
                        (heard - shown).abs() < 0.05,
                        "{sr} {tone_hz} {frequency}: {heard} vs {shown}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_glide_moves_evenly_and_silence_leaves_it_where_sound_would() {
        for sr in [44_100.0, 96_000.0] {
            let (mut heard, mut slept) = (ToneGlide::new(900.0, sr), ToneGlide::new(900.0, sr));
            heard.set_target(9_000.0);
            slept.set_target(9_000.0);
            let mut tuned = None;
            for _ in 0..777 {
                tuned = heard.step().or(tuned);
            }
            let asleep = slept.advance_silent(777);
            assert!((tuned.unwrap() - asleep.unwrap()).abs() < 1e-6);
            assert!((heard.current() - slept.current()).abs() < 1e-6);
            assert!((heard.finish() - 9_000.0).abs() < 1e-6);
        }
    }
}
