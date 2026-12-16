//! Low-pass at Voice Rack output. The same response drives sound and the rack plot.
use super::filter::{svf_damping, svf_transfer, Svf, SvfCoeffs};
use super::math::{
    control_stride_mask, lin_to_db_f64, one_pole_coeff_ms, sanitize_clamp_f32, sanitize_sample_f64,
    sanitize_sample_rate, smoothstep_f32, LogSmoother, Smoother, BYPASS_FADE_MS,
};
use crate::rack::{FilterMode, RackParam};

const CONTROL_HZ: f64 = 6000.0;
const SLEW_MS: f32 = 4.0;
const OPEN_BAND_HZ: f32 = 2000.0;
const FULL_RESONANCE: f32 = 0.16;

#[derive(Clone, Copy, PartialEq)]
struct Setting {
    cutoff: f32,
    resonance: f32,
}

impl Setting {
    fn new(cutoff: f32, resonance: f32) -> Self {
        let (lo, hi) = RackParam::Cutoff.range();
        let (min, max) = RackParam::Resonance.range();
        Self {
            cutoff: sanitize_clamp_f32(cutoff, lo, hi, hi),
            resonance: sanitize_clamp_f32(resonance, min, max, min),
        }
    }

    fn opening(self) -> f64 {
        let distance = RackParam::Cutoff.range().1 - self.cutoff;
        let high = 1.0 - smoothstep_f32(distance / OPEN_BAND_HZ);
        let flat = 1.0 - smoothstep_f32(self.resonance / FULL_RESONANCE);
        f64::from(high) * f64::from(flat)
    }
}

/// With opening h, the normalized analog numerator is 1 + k h s + h² s².
/// At zero resonance the response is ((1 + h s) / (1 + s))². Moving
/// both zeros toward the poles avoids a cancellation notch near Nyquist.
#[inline]
fn combine(input: f64, low: f64, band: f64, k: f64, h: f64) -> f64 {
    let dry = h * h;
    dry * input + (1.0 - dry) * low + k * h * (1.0 - h) * band
}

/// Stereo rack filter with one sample clock for settled and moving controls.
pub struct RackLowPass {
    rate: f64,
    target: Setting,
    cutoff: LogSmoother,
    coeff: f64,
    resonance: Smoother,
    opening: f64,
    max_delta: f64,
    svf: Svf,
    coeffs: SvfCoeffs,
    tick: u32,
    mask: u32,
    moving: bool,
}

impl RackLowPass {
    pub fn new(sample_rate: f64, cutoff: f32, resonance: f32) -> Self {
        let rate = sanitize_sample_rate(sample_rate);
        let target = Setting::new(cutoff, resonance);
        let (lo, hi) = RackParam::Cutoff.range();
        let hz = f64::from(target.cutoff);
        Self {
            rate,
            target,
            cutoff: LogSmoother::new_clamped(hz, f64::from(lo), f64::from(hi)),
            coeff: one_pole_coeff_ms(SLEW_MS, rate),
            resonance: Smoother::new(f64::from(target.resonance), SLEW_MS, rate),
            opening: target.opening(),
            max_delta: 1000.0 / (rate * f64::from(BYPASS_FADE_MS)),
            svf: Svf::default(),
            coeffs: SvfCoeffs::new(rate, hz, target.resonance),
            tick: 0,
            mask: control_stride_mask(rate, CONTROL_HZ),
            moving: false,
        }
    }

    /// Magnitude of the settled response, including the high-frequency transition.
    pub fn magnitude_db(cutoff: f32, resonance: f32, freq_hz: f64, sample_rate: f64) -> f64 {
        let setting = Setting::new(cutoff, resonance);
        let h = setting.opening();
        if h == 1.0 {
            return 0.0;
        }
        let response = |mode| {
            svf_transfer(
                mode,
                setting.cutoff,
                setting.resonance,
                freq_hz,
                sample_rate,
            )
        };
        let (lr, li) = response(FilterMode::LowPass);
        if h == 0.0 {
            return lin_to_db_f64(lr.hypot(li));
        }
        let (br, bi) = response(FilterMode::BandPass);
        let k = svf_damping(setting.resonance);
        lin_to_db_f64(combine(1.0, lr, br, k, h).hypot(combine(0.0, li, bi, k, h)))
    }

    pub fn set_target(&mut self, cutoff: f32, resonance: f32) {
        let target = Setting::new(cutoff, resonance);
        if self.target == target {
            return;
        }
        if target.cutoff != self.target.cutoff {
            self.cutoff.set_target(f64::from(target.cutoff));
        }
        self.resonance.set_target(f64::from(target.resonance));
        self.target = target;
        self.moving = true;
    }

    pub fn is_open(&self) -> bool {
        !self.moving && self.opening == 1.0
    }

    pub fn quiet(&self) -> bool {
        self.svf.quiet()
    }

    #[inline]
    fn advance(&mut self) {
        let hz = self.cutoff.step(self.coeff);
        let resonance = self.resonance.next() as f32;
        let desired = Setting {
            cutoff: hz as f32,
            resonance,
        }
        .opening();
        let was_open = self.opening == 1.0;
        // A large cutoff jump can traverse the entire band in a few
        // samples even with a smoothed logarithmic frequency.
        self.opening = desired.clamp(self.opening - self.max_delta, self.opening + self.max_delta);
        self.moving =
            !(self.cutoff.is_settled() && self.resonance.is_settled() && self.opening == desired);
        if self.opening == 1.0 {
            if !was_open {
                self.svf.reset();
            }
            self.tick = 0;
        } else if was_open || self.tick == 0 || !self.moving {
            self.coeffs = SvfCoeffs::new(self.rate, hz, resonance);
        }
    }

    #[inline]
    pub fn process(&mut self, input: [f64; 2]) -> [f64; 2] {
        let input = input.map(sanitize_sample_f64);
        if self.moving {
            self.advance();
        }
        if self.opening == 1.0 {
            return input;
        }
        self.tick = self.tick.wrapping_add(1) & self.mask;
        if self.opening == 0.0 {
            return self
                .svf
                .process_stereo(input, self.coeffs, FilterMode::LowPass);
        }
        let (low, band, _) = self.svf.process_stereo_all(input, self.coeffs);
        std::array::from_fn(|ch| combine(input[ch], low[ch], band[ch], self.coeffs.k, self.opening))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];

    #[test]
    fn settled_rack_response_matches_the_display_and_has_no_passband_notch() {
        for rate in RATES {
            let sr = f64::from(rate);
            for (cutoff, q) in [
                (18_000., 0.),
                (18_500., 0.),
                (19_400., 0.05),
                (19_990., 0.13),
                (20_000., 0.4),
            ] {
                for frequency in [1_000., 8_000., 16_000., 19_000.] {
                    let mut filter = RackLowPass::new(sr, cutoff, q);
                    let mut projected = [0.; 2];
                    let n = rate as usize / 50;
                    for i in 0..2 * n {
                        let (sin, cos) = (TAU * frequency * i as f64 / sr).sin_cos();
                        let [l, r] = filter.process([sin, -sin]);
                        assert_eq!(l, -r);
                        if i >= n {
                            projected[0] += sin * l;
                            projected[1] += cos * l;
                        }
                    }
                    let measured = lin_to_db_f64(2. * projected[0].hypot(projected[1]) / n as f64);
                    let display = RackLowPass::magnitude_db(cutoff, q, frequency, sr);
                    assert!(
                        (measured - display).abs() < 0.001,
                        "{sr} {cutoff} {q} {frequency}: {measured} vs {display}"
                    );
                }
            }
            // At zero resonance opening the filter cannot make any frequency quieter.
            for freq in [1_000., 8_000., 16_000., 19_000., sr * 0.49] {
                let mut prior = f64::NEG_INFINITY;
                for hz in (18_000..=20_000).step_by(10) {
                    let gain = RackLowPass::magnitude_db(hz as f32, 0., freq, sr);
                    assert!(
                        gain >= prior - 1e-6 && gain <= 1e-6,
                        "{sr} {freq} {hz}: {prior} to {gain}"
                    );
                    prior = gain;
                }
                assert_eq!(prior, 0.0);
            }
        }
    }

    #[test]
    fn opening_and_reclosing_preserve_the_dry_frame_without_replaying_tail() {
        for rate in RATES {
            let sr = f64::from(rate);
            let mut filter = RackLowPass::new(sr, 900., 0.9);
            filter.process([1., -1.]);
            filter.set_target(20_000., 0.);
            for _ in 0..rate / 5 {
                filter.process([0.1, -0.1]);
            }
            assert!(filter.is_open() && filter.quiet());
            for frame in [[1.25, -1.5], [-0.25, 0.5], [0., 0.]] {
                assert_eq!(filter.process(frame), frame);
            }
            filter.set_target(2_000., 0.92);
            for _ in 0..rate / 10 {
                assert_eq!(filter.process([0.; 2]), [0.; 2]);
            }
            assert!(!filter.is_open());
        }
    }

    #[test]
    fn modulated_cutoff_and_resonance_cross_the_open_region_smoothly() {
        for rate in RATES {
            let sr = f64::from(rate);
            let mut filter = RackLowPass::new(sr, 20_000., 0.);
            let mut worst = 0.0_f64;
            for i in 0..rate {
                if i % (rate / 40) == 0 {
                    let (cut, q) = [
                        (19_880., 0.),
                        (19_920., 0.),
                        (20_000., 0.0011),
                        (20_000., 0.0),
                    ][(i / (rate / 40)) as usize % 4];
                    filter.set_target(cut, q);
                }
                let t = i as f64 / sr;
                let tone = (TAU * 16_000. * t).sin();
                let chord = 0.25
                    * ((TAU * 220. * t).sin() + (TAU * 277. * t).sin() + (TAU * 330. * t).sin());
                let input = [tone, chord];
                let out = filter.process(input);
                for (a, b) in input.into_iter().zip(out) {
                    assert!(b.is_finite());
                    worst = worst.max((a - b).abs());
                }
            }
            assert!(worst < 0.022, "{sr}: peak departure {worst}");
            eprintln!("{rate} Hz peak departure from dry during repeated crossings {worst:.6}");
        }
    }

    #[test]
    fn invalid_input_cannot_contaminate_the_dry_path_or_filter_state() {
        for hz in [20_000., 19_000., 500.] {
            let mut filter = RackLowPass::new(48_000., hz, 0.);
            assert_eq!(filter.process([f64::NAN, f64::INFINITY]), [0.; 2]);
            filter.set_target(18_900., 0.02);
            assert_eq!(filter.process([f64::NEG_INFINITY, f64::NAN]), [0.; 2]);
            assert_eq!(filter.process([0.; 2]), [0.; 2]);
            assert!(filter.quiet());
        }
    }

    #[test]
    fn the_rack_owns_its_parameter_bounds_and_control_cadence() {
        for (rate, stride) in [(44_100., 8), (48_000., 8), (96_000., 16), (192_000., 32)] {
            let mut filter = RackLowPass::new(rate, f32::NAN, f32::NAN);
            assert!(filter.is_open());
            assert_eq!(filter.mask + 1, stride);
            filter.set_target(-1., 1.);
            assert_eq!(filter.target.cutoff, RackParam::Cutoff.range().0);
            assert_eq!(filter.target.resonance, RackParam::Resonance.range().1);
            filter.set_target(f32::NAN, 0.);
            assert_eq!(filter.target.cutoff, RackParam::Cutoff.range().1);
        }
    }
}
