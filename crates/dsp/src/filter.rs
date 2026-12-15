//! Zero-delay-feedback (TPT/ZDF) multi-mode State Variable Filter (`Svf`),
//! 4-pole nonlinear TB-303 Acid Ladder (`AcidLadder`, unified `k = 3.85`),
//! exact complex frequency responses (including parallel dry/wet mix), and the filter
//! stage built on them: [`FilterStage`] is the one signal path, which the mixer's
//! [`RhythmicFilter`] and a voice's filter module each run.

use crate::biquad::{prewarped_freq_ratio, TptOnePoleLpf};
use crate::bounds;
use crate::env::{CompiledFilterPattern, RhythmicEnv};
use crate::fade::{BypassFader, BypassStep, Crossing, Crossover, TAIL_SILENCE_FLOOR_F64};
use crate::finite::{flush_denormal, sanitize_clamp, sanitize_frame, sanitize_sample};
use crate::gain::mix_stereo;
use crate::level::lin_to_db;
use crate::pitch::octaves_to_ratio;
use crate::rate::{
    clamp_freq_hz, control_stride_last_tick, control_stride_mask, sanitize_sample_rate,
    NYQUIST_SAFE_RATIO,
};
use crate::saturate::SoftClipCoeffs;
use crate::smooth::{one_pole_coeff_ms, LogSmoother, Smoother};
use crate::tempo::Bpm;
use std::f64::consts::PI;

modes! {
    /// The response a filter stage has.
    #[derive(Default)]
    pub enum FilterMode {
        #[default]
        LowPass,
        BandPass,
        HighPass,
        AcidLowPass,
        LowPass6,
    }
}

/// Settings of the stereo resonant multi-mode filter (LP / BP / HP / Acid LP / LP 6 dB).
///
/// With `env_amount == 0.0` (the default) it is a static filter; otherwise the
/// rhythmic envelope it is given sweeps the cutoff by up to that many octaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPatch {
    pub mode: FilterMode,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub drive: f32,
    pub mix: f32,
    /// Bipolar rhythmic envelope depth in octaves (`-4.0..=+4.0`). `0.0` = static filter.
    pub env_amount: f32,
    /// Rhythmic envelope exponential decay time in milliseconds (`15.0..=1500.0`).
    pub env_decay_ms: f32,
}

impl Default for FilterPatch {
    fn default() -> Self {
        Self {
            mode: FilterMode::LowPass,
            cutoff_hz: 1600.0,
            resonance: 0.35,
            drive: 0.0,
            mix: 1.0,
            env_amount: 0.0,
            env_decay_ms: 240.0,
        }
    }
}

/// The lowest cutoff a filter is tuned to, in hertz.
pub const LOWEST_CUTOFF_HZ: f64 = 20.0;

/// Cutoff threshold (Hz) above which a flat (`resonance <= SVF_BYPASS_RESONANCE_EPS`)
/// low-pass voice/bus filter is considered transparently bypassed.
pub const SVF_BYPASS_CUTOFF_HZ: f32 = 19_900.0;
/// Resonance threshold at or below which a wide-open low-pass filter can bypass cleanly.
pub const SVF_BYPASS_RESONANCE_EPS: f32 = 0.001;

/// Unified Acid Ladder resonance feedback constant (`k = 3.85 * resonance`).
pub(crate) const ACID_LADDER_K_SCALE: f64 = 3.85;
/// Unified Acid Ladder bass compensation slope (`1.0 + 0.55 * k`).
pub(crate) const ACID_BASS_COMP_SCALE: f64 = 0.55;
/// Velocity threshold above which Acid Ladder accent engages.
/// Sits cleanly above Cadence's default `Step.velocity = 0.80` so normal notes keep
/// their authored `filter_decay_ms`, while accented (`>= 0.90` / `1.0`) hits kick in crisply.
pub const ACID_ACCENT_THRESHOLD: f64 = 0.85;
/// Maximum native `ModuleParam::VelAmount` (`4.0` octaves), used to normalize
/// Acid Ladder accent resonance boost across the full parameter range.
pub const ACID_FILTER_VEL_MAX: f64 = 4.0;

/// Normalized Acid Ladder accent strength in `[0.0, 1.0]` for `velocity`.
/// Returns `0.0` at or below `ACID_ACCENT_THRESHOLD` (`0.85`) and ramps linearly to `1.0` at `1.0`.
#[inline]
pub fn acid_accent_amount(velocity: f64) -> f64 {
    if !velocity.is_finite() {
        return 0.0;
    }
    ((velocity - ACID_ACCENT_THRESHOLD) / (1.0 - ACID_ACCENT_THRESHOLD)).clamp(0.0, 1.0)
}

/// Effective filter envelope decay time (ms) for Acid Ladder voices.
/// Accented hits (`velocity > ACID_ACCENT_THRESHOLD` with `filter_vel_amount > 0`) snap
/// decay shorter without ever lengthening an already-short decay; default (`0.80`) and
/// non-accented notes leave `filter_decay_ms` untouched.
#[inline]
pub fn acid_filter_decay_ms(
    mode: FilterMode,
    filter_decay_ms: f32,
    filter_vel_amount: f32,
    velocity: f32,
) -> f32 {
    if mode == FilterMode::AcidLowPass
        && filter_vel_amount > 0.0
        && acid_accent_amount(f64::from(velocity)) > 1e-4
    {
        (filter_decay_ms * 0.48)
            .clamp(42.0, 210.0)
            .min(filter_decay_ms)
    } else {
        filter_decay_ms
    }
}

/// Filter cutoff octave offset and effective resonance contributed by velocity / accent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcidAccentMod {
    pub cutoff_octaves: f64,
    pub resonance: f32,
}

/// Compute velocity-driven filter cutoff octave boost and effective resonance for any `FilterMode`.
///
/// - `FilterMode::AcidLowPass` with `filter_vel_amount > 0`: applies the smooth above-threshold
///   [`acid_accent_amount`] "wow" curve and boosts resonance normalized by [`ACID_FILTER_VEL_MAX`].
/// - Standard `Svf` modes: responds smoothly across the full `0.0..=1.0` velocity range without
///   altering resonance.
#[inline]
pub fn filter_velocity_mod(
    mode: FilterMode,
    velocity: f64,
    filter_envelope: f64,
    filter_vel_amount: f32,
    base_resonance: f32,
) -> AcidAccentMod {
    let vel = crate::finite::sanitize_unit(velocity);
    let env = crate::finite::sanitize_unit(filter_envelope);
    let vel_amt = if filter_vel_amount.is_finite() {
        f64::from(filter_vel_amount)
    } else {
        0.0
    };
    let base_res = if base_resonance.is_finite() {
        base_resonance.clamp(0.0, 0.95)
    } else {
        0.0
    };
    if mode == FilterMode::AcidLowPass && vel_amt > 0.0 {
        let accent = acid_accent_amount(vel);
        let wow = env * (1.35 - 0.35 * env) + 0.18;
        let cutoff_octaves = accent * vel_amt * wow;
        let knob = (vel_amt / ACID_FILTER_VEL_MAX).clamp(0.0, 1.0);
        let boost = (accent * knob * (0.28 + 0.72 * env) * 0.14) as f32;
        AcidAccentMod {
            cutoff_octaves,
            resonance: (base_res + boost).clamp(0.0, 0.95),
        }
    } else {
        let cutoff_octaves = if vel_amt != 0.0 {
            vel * vel_amt * (env + 0.25)
        } else {
            0.0
        };
        AcidAccentMod {
            cutoff_octaves,
            resonance: base_res,
        }
    }
}

/// Precomputed 2-pole TPT/ZDF State Variable Filter coefficients.
#[derive(Clone, Copy, Debug)]
pub struct SvfCoeffs {
    pub a1: f64,
    pub a2: f64,
    pub a3: f64,
    pub k: f64,
}

impl SvfCoeffs {
    #[inline]
    pub fn new(sample_rate: f64, cutoff_hz: f64, resonance: f32) -> Self {
        let res = f64::from(if resonance.is_finite() {
            resonance.clamp(0.0, 0.95)
        } else {
            0.0
        });
        Self::with_damping(sample_rate, cutoff_hz, 2.0 - 1.98 * res)
    }

    /// Construct 2-pole TPT/ZDF State Variable Filter coefficients directly from a
    /// continuous-time damping factor `k = 1 / Q` (e.g. Butterworth `k = sqrt(2)`).
    #[inline]
    pub fn with_damping(sample_rate: f64, cutoff_hz: f64, k: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let fc = clamp_freq_hz(cutoff_hz, LOWEST_CUTOFF_HZ, sr, LOWEST_CUTOFF_HZ);
        let k = if k.is_finite() {
            k.clamp(0.05, 4.0)
        } else {
            std::f64::consts::SQRT_2
        };
        let g = (PI * fc / sr).tan();
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            a1,
            a2,
            a3: g * a2,
            k,
        }
    }
}

/// Stereo/mono 2-pole TPT/ZDF State Variable Filter (`f64`, denormal flush, NaN guard).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: [f64; 2],
    ic2: [f64; 2],
}

impl Svf {
    #[inline]
    pub fn reset(&mut self) {
        self.ic1 = [0.0; 2];
        self.ic2 = [0.0; 2];
    }

    #[inline]
    fn step_channel_all(&mut self, ch: usize, input: f64, coeff: SvfCoeffs) -> (f64, f64, f64) {
        let x = sanitize_sample(input);
        let v3 = x - self.ic2[ch];
        let band = coeff.a1 * self.ic1[ch] + coeff.a2 * v3;
        let low = self.ic2[ch] + coeff.a2 * self.ic1[ch] + coeff.a3 * v3;
        self.ic1[ch] = flush_denormal(2.0 * band - self.ic1[ch]);
        self.ic2[ch] = flush_denormal(2.0 * low - self.ic2[ch]);
        let high = x - coeff.k * band - low;
        (low, band, high)
    }

    #[inline]
    fn select_mode(mode: FilterMode, low: f64, band: f64, high: f64) -> f64 {
        match mode {
            FilterMode::LowPass | FilterMode::AcidLowPass | FilterMode::LowPass6 => low,
            FilterMode::BandPass => band,
            FilterMode::HighPass => high,
        }
    }

    #[inline]
    fn step_channel(&mut self, ch: usize, input: f64, coeff: SvfCoeffs, mode: FilterMode) -> f64 {
        let (low, band, high) = self.step_channel_all(ch, input, coeff);
        Self::select_mode(mode, low, band, high)
    }

    #[inline]
    pub fn process_mono(&mut self, input: f64, coeff: SvfCoeffs, mode: FilterMode) -> f64 {
        self.step_channel(0, input, coeff, mode)
    }

    #[inline]
    pub fn process_stereo(
        &mut self,
        input: [f64; 2],
        coeff: SvfCoeffs,
        mode: FilterMode,
    ) -> [f64; 2] {
        [
            self.step_channel(0, input[0], coeff, mode),
            self.step_channel(1, input[1], coeff, mode),
        ]
    }

    /// Process one stereo frame and return `(low, band, high)` simultaneously so callers
    /// can crossfade between SVF modes without double-stepping filter state.
    #[inline]
    pub fn process_stereo_all(
        &mut self,
        input: [f64; 2],
        coeff: SvfCoeffs,
    ) -> ([f64; 2], [f64; 2], [f64; 2]) {
        let (l0, b0, h0) = self.step_channel_all(0, input[0], coeff);
        let (l1, b1, h1) = self.step_channel_all(1, input[1], coeff);
        ([l0, l1], [b0, b1], [h0, h1])
    }

    /// Whether both integrator states on both channels have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.ic1.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR_F64)
            && self.ic2.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR_F64)
    }
}

/// Precomputed 4-pole ZDF Acid Ladder coefficients (`k = 3.85 * res`).
#[derive(Clone, Copy, Debug)]
pub struct AcidCoeffs {
    pub g_big: f64,
    pub k: f64,
    pub bass_comp: f64,
    pub inv_denom: f64,
}

impl AcidCoeffs {
    #[inline]
    pub fn new(sample_rate: f64, cutoff_hz: f64, resonance: f32) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let fc = clamp_freq_hz(cutoff_hz, LOWEST_CUTOFF_HZ, sr, LOWEST_CUTOFF_HZ);
        let res = f64::from(if resonance.is_finite() {
            resonance.clamp(0.0, 0.95)
        } else {
            0.0
        });
        let g = (PI * fc / sr).tan();
        let g_big = g / (1.0 + g);
        let k = ACID_LADDER_K_SCALE * res;
        let g2 = g_big * g_big;
        let g4 = g2 * g2;
        Self {
            g_big,
            k,
            bass_comp: 1.0 + ACID_BASS_COMP_SCALE * k,
            inv_denom: 1.0 / (1.0 + k * g4),
        }
    }
}

/// Stereo/mono 4-pole ZDF nonlinear Acid Ladder low-pass filter (`24 dB/oct`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AcidLadder {
    s: [[f64; 4]; 2],
}

impl AcidLadder {
    #[inline]
    pub fn reset(&mut self) {
        self.s = [[0.0; 4]; 2];
    }

    #[inline]
    fn step_channel(&mut self, ch: usize, input: f64, coeff: AcidCoeffs) -> f64 {
        let x = sanitize_sample(input);
        let g = coeff.g_big;
        let om = 1.0 - g;
        let st = &mut self.s[ch];
        let s_sum = om * (st[3] + g * (st[2] + g * (st[1] + g * st[0])));
        let raw_u = (x * coeff.bass_comp - coeff.k * s_sum) * coeff.inv_denom;
        let mut sig = 1.6 * (raw_u * 0.625).tanh();
        for state in st.iter_mut() {
            let v = g * (sig - *state);
            let y = v + *state;
            *state = flush_denormal(y + v);
            sig = y;
        }
        sig
    }

    #[inline]
    pub fn process_mono(&mut self, input: f64, coeff: AcidCoeffs) -> f64 {
        self.step_channel(0, input, coeff)
    }

    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2], coeff: AcidCoeffs) -> [f64; 2] {
        [
            self.step_channel(0, input[0], coeff),
            self.step_channel(1, input[1], coeff),
        ]
    }

    /// Whether all 4 stages on both channels have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.s
            .iter()
            .flatten()
            .all(|v| v.abs() < TAIL_SILENCE_FLOOR_F64)
    }
}

/// Exact complex transfer function `H(jω) = (re, im)` of the TPT/ZDF State Variable Filter.
#[inline]
pub fn svf_transfer(
    mode: FilterMode,
    cutoff_hz: f32,
    resonance: f32,
    freq_hz: f64,
    sample_rate: f64,
) -> (f64, f64) {
    let u = prewarped_freq_ratio(
        f64::from(cutoff_hz),
        freq_hz,
        LOWEST_CUTOFF_HZ,
        1_000.0,
        sample_rate,
    );
    let res = sanitize_clamp(f64::from(resonance), 0.0, 0.95, 0.0);
    let k = 2.0 - 1.98 * res;
    let d_re = 1.0 - u * u;
    let d_im = k * u;
    let denom_sq = (d_re * d_re + d_im * d_im).max(1e-24);
    match mode {
        FilterMode::LowPass | FilterMode::AcidLowPass | FilterMode::LowPass6 => {
            (d_re / denom_sq, -d_im / denom_sq)
        }
        FilterMode::BandPass => (u * d_im / denom_sq, u * d_re / denom_sq),
        FilterMode::HighPass => (-u * u * d_re / denom_sq, u * u * d_im / denom_sq),
    }
}

/// Exact complex transfer function `H(jω) = (re, im)` of the bilinear/TPT 1-pole
/// `6 dB/oct` low-pass filter (`H(s) = 1 / (1 + s/ωc)`).
#[inline]
pub fn one_pole_lpf_transfer(cutoff_hz: f32, freq_hz: f64, sample_rate: f64) -> (f64, f64) {
    let u = prewarped_freq_ratio(
        f64::from(cutoff_hz),
        freq_hz,
        LOWEST_CUTOFF_HZ,
        1_000.0,
        sample_rate,
    );
    let denom = (1.0 + u * u).max(1e-24);
    (1.0 / denom, -u / denom)
}

/// Exact small-signal complex transfer function `H(jω) = (re, im)` of the 4-pole
/// ZDF Acid Ladder (`k = 3.85 * res`, bass compensation `1 + 0.55 * k`).
#[inline]
pub fn acid_ladder_transfer(
    cutoff_hz: f32,
    resonance: f32,
    freq_hz: f64,
    sample_rate: f64,
) -> (f64, f64) {
    let u = prewarped_freq_ratio(
        f64::from(cutoff_hz),
        freq_hz,
        LOWEST_CUTOFF_HZ,
        1_000.0,
        sample_rate,
    );
    let res = sanitize_clamp(f64::from(resonance), 0.0, 0.95, 0.0);
    let k = ACID_LADDER_K_SCALE * res;
    let u2 = u * u;
    let u4 = u2 * u2;
    let d_re = 1.0 - 6.0 * u2 + u4 + k;
    let d_im = 4.0 * u * (1.0 - u2);
    let denom_sq = (d_re * d_re + d_im * d_im).max(1e-24);
    let num = 1.0 + ACID_BASS_COMP_SCALE * k;
    (num * d_re / denom_sq, -num * d_im / denom_sq)
}

/// Exact complex transfer function `H(jω) = (re, im)` for any `FilterMode`.
#[inline]
pub fn filter_transfer(
    mode: FilterMode,
    cutoff_hz: f32,
    resonance: f32,
    freq_hz: f64,
    sample_rate: f64,
) -> (f64, f64) {
    match mode {
        FilterMode::AcidLowPass => acid_ladder_transfer(cutoff_hz, resonance, freq_hz, sample_rate),
        FilterMode::LowPass6 => one_pole_lpf_transfer(cutoff_hz, freq_hz, sample_rate),
        _ => svf_transfer(mode, cutoff_hz, resonance, freq_hz, sample_rate),
    }
}

/// Exact linear magnitude `|H(jω)|` for any `FilterMode`.
#[inline]
pub fn filter_magnitude(
    mode: FilterMode,
    cutoff_hz: f32,
    resonance: f32,
    freq_hz: f64,
    sample_rate: f64,
) -> f64 {
    let (re, im) = filter_transfer(mode, cutoff_hz, resonance, freq_hz, sample_rate);
    re.hypot(im)
}

/// Exact magnitude response in decibels for any `FilterMode` (`-120 dB` floor).
#[inline]
pub fn filter_magnitude_db(
    mode: FilterMode,
    cutoff_hz: f32,
    resonance: f32,
    freq_hz: f64,
    sample_rate: f64,
) -> f64 {
    lin_to_db(filter_magnitude(
        mode,
        cutoff_hz,
        resonance,
        freq_hz,
        sample_rate,
    ))
}

/// Exact parallel dry/wet magnitude response in decibels: `|(1 - mix) + mix * H(jω)|`,
/// accounting for complex phase interaction between dry and filtered paths.
#[inline]
pub fn filter_mix_magnitude_db(
    mode: FilterMode,
    cutoff_hz: f32,
    resonance: f32,
    mix: f32,
    freq_hz: f64,
    sample_rate: f64,
) -> f64 {
    let m = sanitize_clamp(f64::from(mix), 0.0, 1.0, 1.0);
    let (h_re, h_im) = filter_transfer(mode, cutoff_hz, resonance, freq_hz, sample_rate);
    let re = (1.0 - m) + m * h_re;
    let im = m * h_im;
    lin_to_db(re.hypot(im))
}

/// How long a setting of the mixer's filter takes to reach where it is set, in
/// milliseconds.
const GLIDE_MS: f32 = 4.0;
/// How often the mixer's filter is tuned again while what moves its cutoff moves, in
/// hertz.
const RETUNE_HZ: f64 = 6_000.0;

/// The filters a stage holds: one for each way of filtering that its modes take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Topology {
    /// The state-variable filter, whose outputs are the low-, band- and high-pass modes.
    StateVariable,
    /// The acid ladder.
    Ladder,
    /// The one-pole low-pass.
    OnePole,
}

impl Topology {
    const ALL: [Self; 3] = [Self::StateVariable, Self::Ladder, Self::OnePole];

    /// The topology that filters in `mode`.
    #[inline]
    const fn of(mode: FilterMode) -> Self {
        match mode {
            FilterMode::LowPass | FilterMode::BandPass | FilterMode::HighPass => {
                Self::StateVariable
            }
            FilterMode::AcidLowPass => Self::Ladder,
            FilterMode::LowPass6 => Self::OnePole,
        }
    }

    /// Its place in a set of topologies held as bits.
    #[inline]
    const fn bit(self) -> u8 {
        match self {
            Self::StateVariable => 1,
            Self::Ladder => 2,
            Self::OnePole => 4,
        }
    }

    /// The topologies one frame of a crossing runs.
    #[inline]
    const fn run_by(crossing: Crossing<FilterMode>) -> u8 {
        match crossing {
            Crossing::One(mode) => Self::of(mode).bit(),
            Crossing::Two { from, to, .. } => Self::of(from).bit() | Self::of(to).bit(),
        }
    }
}

/// The path a filter puts one stereo sound through: driven into a soft clip as hard as
/// it is asked, filtered in its mode, and mixed with the sound that came in.
///
/// The mixer's [`RhythmicFilter`] and a voice's filter module each run one. Each tunes
/// it to the cutoff it has arrived at, with whatever moves the cutoff already applied,
/// and hands it the drive and the mix for each frame. A change of mode crosses over
/// through a [`Crossover`]. A filter that comes into the path, by a change of mode or
/// one that was waiting, starts holding nothing; every filter in the path is tuned to
/// where the stage is.
///
/// Nothing is in the path that a setting does not ask for. With no mix, what comes in
/// goes out as it came. Nothing is allocated.
#[derive(Clone, Copy, Debug)]
pub struct FilterStage {
    sample_rate: f64,
    mode: Crossover<FilterMode>,
    /// The topologies the last frame ran, as bits.
    in_path: u8,
    svf: Svf,
    acid: AcidLadder,
    one_pole: TptOnePoleLpf,
    svf_coeffs: SvfCoeffs,
    acid_coeffs: AcidCoeffs,
    /// Where every filter in the path is tuned.
    cutoff_hz: f64,
    resonance: f32,
    /// The drive the shape below was worked out for, as bits.
    shaped_by: u64,
    shape: SoftClipCoeffs,
    #[cfg(test)]
    retunes: u64,
}

impl FilterStage {
    /// A stage at `sample_rate` in `mode`, tuned to `cutoff_hz` and `resonance` and
    /// holding no sound.
    pub fn new(sample_rate: f64, mode: FilterMode, cutoff_hz: f64, resonance: f32) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let cutoff_hz = clamp_freq_hz(cutoff_hz, LOWEST_CUTOFF_HZ, sample_rate, LOWEST_CUTOFF_HZ);
        Self {
            sample_rate,
            mode: Crossover::new(mode, sample_rate),
            in_path: Topology::of(mode).bit(),
            svf: Svf::default(),
            acid: AcidLadder::default(),
            one_pole: TptOnePoleLpf::new(sample_rate, cutoff_hz),
            svf_coeffs: SvfCoeffs::new(sample_rate, cutoff_hz, resonance),
            acid_coeffs: AcidCoeffs::new(sample_rate, cutoff_hz, resonance),
            cutoff_hz,
            resonance,
            shaped_by: 0.0_f64.to_bits(),
            shape: SoftClipCoeffs::BYPASS,
            #[cfg(test)]
            retunes: 0,
        }
    }

    /// The rate it runs at, in hertz.
    #[inline]
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// The mode it rests in or is on its way to: the last one asked for.
    #[inline]
    pub fn mode(&self) -> FilterMode {
        self.mode.target()
    }

    /// How many times a filter's coefficients have been worked out.
    #[cfg(test)]
    pub(crate) fn retunes(&self) -> u64 {
        self.retunes
    }

    /// Asks for `mode`, which is crossed over to.
    #[inline]
    pub fn set_mode(&mut self, mode: FilterMode) {
        self.mode.set(mode);
    }

    /// Tunes every filter in the path to `cutoff_hz`, kept within what the stage can be
    /// tuned to, and `resonance`. Whatever moves the cutoff is the caller's to have
    /// applied. A cutoff that is not finite leaves it where it is. Nothing is worked out
    /// again when neither has moved.
    #[inline]
    pub fn tune(&mut self, cutoff_hz: f64, resonance: f32) {
        let cutoff_hz = clamp_freq_hz(
            cutoff_hz,
            LOWEST_CUTOFF_HZ,
            self.sample_rate,
            self.cutoff_hz,
        );
        if cutoff_hz.to_bits() == self.cutoff_hz.to_bits()
            && resonance.to_bits() == self.resonance.to_bits()
        {
            return;
        }
        self.cutoff_hz = cutoff_hz;
        self.resonance = resonance;
        for topology in Topology::ALL {
            if self.in_path & topology.bit() != 0 {
                self.retune(topology);
            }
        }
    }

    /// Works out the coefficients of one topology for where the stage is tuned.
    #[inline]
    fn retune(&mut self, topology: Topology) {
        #[cfg(test)]
        {
            self.retunes = self.retunes.wrapping_add(1);
        }
        let (sample_rate, cutoff_hz, resonance) =
            (self.sample_rate, self.cutoff_hz, self.resonance);
        match topology {
            Topology::StateVariable => {
                self.svf_coeffs = SvfCoeffs::new(sample_rate, cutoff_hz, resonance);
            }
            Topology::Ladder => {
                self.acid_coeffs = AcidCoeffs::new(sample_rate, cutoff_hz, resonance);
            }
            Topology::OnePole => self.one_pole.set_cutoff(sample_rate, cutoff_hz),
        }
    }

    /// Empties one topology of the sound it holds.
    #[inline]
    fn empty(&mut self, topology: Topology) {
        match topology {
            Topology::StateVariable => self.svf.reset(),
            Topology::Ladder => self.acid.reset(),
            Topology::OnePole => self.one_pole.reset(),
        }
    }

    /// Whether one topology holds nothing that would still be heard.
    #[inline]
    fn holds_nothing(&self, topology: Topology) -> bool {
        match topology {
            Topology::StateVariable => self.svf.quiet(),
            Topology::Ladder => self.acid.quiet(),
            Topology::OnePole => self.one_pole.quiet(),
        }
    }

    /// Makes the topologies a frame runs the path. One that comes into it starts
    /// holding nothing, tuned to where the stage is.
    #[inline]
    fn take_path(&mut self, path: u8) {
        let coming = path & !self.in_path;
        self.in_path = path;
        if coming == 0 {
            return;
        }
        for topology in Topology::ALL {
            if coming & topology.bit() != 0 {
                self.empty(topology);
                self.retune(topology);
            }
        }
    }

    /// Is at once in the last mode asked for, and keeps the sound it holds.
    #[inline]
    pub fn settle(&mut self) {
        self.mode.settle();
    }

    /// Forgets the sound it holds, and stays where it is set.
    #[inline]
    pub fn clear(&mut self) {
        for topology in Topology::ALL {
            self.empty(topology);
        }
    }

    /// Is at once in the last mode asked for, and forgets the sound it holds.
    #[inline]
    pub fn reset(&mut self) {
        self.settle();
        self.clear();
    }

    /// One frame through it: driven from `0.0` to `1.0`, and the share of the filtered
    /// sound in what goes out.
    #[inline]
    pub fn process(&mut self, input: [f64; 2], drive: f64, mix: f64) -> [f64; 2] {
        let crossing = self.mode.step();
        self.take_path(Topology::run_by(crossing));
        let driven = self.driven(input, drive);
        let wet = match crossing {
            Crossing::One(mode) => self.through(mode, driven),
            Crossing::Two { from, to, share } => {
                let (left, reached) = match (Topology::of(from), Topology::of(to)) {
                    // Two outputs of the one state-variable filter, stepped once.
                    (Topology::StateVariable, Topology::StateVariable) => {
                        let (low, band, high) =
                            self.svf.process_stereo_all(driven, self.svf_coeffs);
                        let output = |mode| {
                            [
                                Svf::select_mode(mode, low[0], band[0], high[0]),
                                Svf::select_mode(mode, low[1], band[1], high[1]),
                            ]
                        };
                        (output(from), output(to))
                    }
                    _ => (self.through(from, driven), self.through(to, driven)),
                };
                let rest = 1.0 - share;
                [
                    left[0] * rest + reached[0] * share,
                    left[1] * rest + reached[1] * share,
                ]
            }
        };
        mix_stereo(input, wet, mix)
    }

    /// The sound driven into the soft clip, whose shape is worked out again only when
    /// the drive has moved.
    #[inline]
    fn driven(&mut self, input: [f64; 2], drive: f64) -> [f64; 2] {
        if drive.to_bits() != self.shaped_by {
            self.shaped_by = drive.to_bits();
            self.shape = SoftClipCoeffs::new(drive);
        }
        [self.shape.shape(input[0]), self.shape.shape(input[1])]
    }

    /// The sound through the filter of one mode.
    #[inline]
    fn through(&mut self, mode: FilterMode, driven: [f64; 2]) -> [f64; 2] {
        match Topology::of(mode) {
            Topology::StateVariable => self.svf.process_stereo(driven, self.svf_coeffs, mode),
            Topology::Ladder => self.acid.process_stereo(driven, self.acid_coeffs),
            Topology::OnePole => self.one_pole.process_stereo(driven),
        }
    }

    /// Moves a change of mode on by `frames`, as that many frames of silence through a
    /// stage that holds nothing would.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        self.mode.advance_silent(frames);
    }

    /// Whether the filters in its path hold nothing that would still be heard.
    #[inline]
    pub fn quiet(&self) -> bool {
        Topology::ALL
            .into_iter()
            .all(|topology| self.in_path & topology.bit() == 0 || self.holds_nothing(topology))
    }
}

/// The mixer's filter: a [`FilterStage`] whose cutoff a rhythmic envelope can sweep,
/// with its settings gliding to where they are set and a bypass that fades. Nothing is
/// allocated.
pub struct RhythmicFilter {
    stage: FilterStage,
    cutoff: LogSmoother,
    cutoff_coeff: f64,
    resonance: Smoother,
    drive: Smoother,
    mix: Smoother,
    bypass: BypassFader,
    env: RhythmicEnv,
    /// How far the envelope at its peak moves the cutoff, in octaves.
    env_octaves: f64,
    last_patch: FilterPatch,
    ctrl_count: u32,
    ctrl_mask: u32,
    has_processed: bool,
}

impl RhythmicFilter {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let default = FilterPatch::default();
        let cutoff_hz = f64::from(default.cutoff_hz);
        let mut f = Self {
            stage: FilterStage::new(sr, default.mode, cutoff_hz, default.resonance),
            cutoff: LogSmoother::new_clamped(cutoff_hz, LOWEST_CUTOFF_HZ, sr * NYQUIST_SAFE_RATIO),
            cutoff_coeff: one_pole_coeff_ms(GLIDE_MS, sr),
            resonance: Smoother::new(f64::from(default.resonance), GLIDE_MS, sr),
            drive: Smoother::new(f64::from(default.drive), GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            env: RhythmicEnv::new(sr),
            env_octaves: 0.0,
            last_patch: default,
            ctrl_count: 0,
            ctrl_mask: control_stride_mask(sr, RETUNE_HZ),
            has_processed: false,
        };
        f.set_parameters(default);
        f
    }

    pub fn reset(&mut self) {
        self.stage.reset();
        self.env.reset();
        self.cutoff.snap_to_target();
        self.resonance.snap(self.resonance.target());
        self.drive.snap(self.drive.target());
        self.mix.snap(self.mix.target());
        self.bypass.reset();
        self.has_processed = false;
        self.ctrl_count = 0;
        self.retune(0.0);
    }

    fn set_parameters_common(&mut self, patch: FilterPatch) {
        let def = FilterPatch::default();
        let (fc_lo, fc_hi) = bounds::CUTOFF_HZ.into_inner();
        let (res_lo, res_hi) = bounds::RESONANCE.into_inner();
        let (drv_lo, drv_hi) = bounds::DRIVE.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let (amt_lo, amt_hi) = bounds::ENV_AMOUNT_OCTAVES.into_inner();
        let (dec_lo, dec_hi) = bounds::ENV_DECAY_MS.into_inner();
        let fc = clamp_freq_hz(
            sanitize_clamp(
                f64::from(patch.cutoff_hz),
                f64::from(fc_lo),
                f64::from(fc_hi),
                f64::from(def.cutoff_hz),
            ),
            f64::from(fc_lo),
            self.stage.sample_rate(),
            f64::from(def.cutoff_hz),
        );
        let res = sanitize_clamp(
            f64::from(patch.resonance),
            f64::from(res_lo),
            f64::from(res_hi),
            f64::from(def.resonance),
        );
        let drv = sanitize_clamp(
            f64::from(patch.drive),
            f64::from(drv_lo),
            f64::from(drv_hi),
            f64::from(def.drive),
        );
        let mix = sanitize_clamp(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let amt = sanitize_clamp(
            f64::from(patch.env_amount),
            f64::from(amt_lo),
            f64::from(amt_hi),
            f64::from(def.env_amount),
        );
        let env_decay_ms = sanitize_clamp(
            f64::from(patch.env_decay_ms),
            f64::from(dec_lo),
            f64::from(dec_hi),
            f64::from(def.env_decay_ms),
        );
        let sanitized = FilterPatch {
            mode: patch.mode,
            cutoff_hz: fc as f32,
            resonance: res as f32,
            drive: drv as f32,
            mix: mix as f32,
            env_amount: amt as f32,
            env_decay_ms: env_decay_ms as f32,
        };
        if self.has_processed && sanitized == self.last_patch {
            return;
        }
        self.last_patch = sanitized;
        self.env_octaves = amt;
        self.stage.set_mode(patch.mode);

        if self.has_processed {
            self.cutoff.set_target(fc);
            self.resonance.set_target(res);
            self.drive.set_target(drv);
            self.mix.set_target(mix);
        } else {
            self.stage.settle();
            self.cutoff.snap(fc);
            self.resonance.snap(res);
            self.drive.snap(drv);
            self.mix.snap(mix);
            self.retune(self.env.current());
        }
    }

    pub fn set_parameters(&mut self, patch: FilterPatch) {
        self.set_parameters_common(patch);
        self.env
            .set_pattern(CompiledFilterPattern::neutral(), patch.env_decay_ms);
    }

    /// Update parameters together with a compiled rhythmic pattern and transport clock.
    pub fn set_parameters_with_clock(
        &mut self,
        patch: FilterPatch,
        compiled: CompiledFilterPattern,
        song_pos: f64,
        bpm: Bpm,
    ) {
        self.set_parameters_common(patch);
        self.env
            .sync_song_pos(compiled, patch.env_decay_ms, song_pos, bpm);
    }

    /// Tunes the stage to the cutoff as far as it has come, swept by the envelope at
    /// `env_level`.
    #[inline]
    fn retune(&mut self, env_level: f64) {
        let swept = octaves_to_ratio(env_level * self.env_octaves);
        self.stage.tune(
            self.cutoff.current() * swept,
            self.resonance.current() as f32,
        );
    }

    #[inline]
    fn advance_smoothers_and_env(&mut self, frames: usize) -> f64 {
        let env_level = if self.env_octaves != 0.0 {
            self.env.advance_silent(frames)
        } else {
            0.0
        };
        self.cutoff.advance_silent(self.cutoff_coeff, frames);
        self.resonance.advance_silent(frames);
        self.drive.advance_silent(frames);
        self.mix.advance_silent(frames);
        env_level
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        if let Some(last_tick) = control_stride_last_tick(self.ctrl_count, self.ctrl_mask, frames) {
            let env_at_tick = self.advance_smoothers_and_env(last_tick + 1);
            self.retune(env_at_tick);
            let rem = frames - 1 - last_tick;
            if rem > 0 {
                self.advance_smoothers_and_env(rem);
            }
        } else {
            self.advance_smoothers_and_env(frames);
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(frames as u32) & self.ctrl_mask;
        self.stage.advance_silent(frames);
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
                self.stage.clear();
                self.bypass.mark_idle();
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::Active(w) => w,
        };

        let env_level = if self.env_octaves != 0.0 {
            self.env.next_sample()
        } else {
            0.0
        };

        self.cutoff.step(self.cutoff_coeff);
        self.resonance.next();
        let drive = self.drive.next();
        let mix = self.mix.next();

        if self.ctrl_count == 0 {
            self.retune(env_level);
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(1) & self.ctrl_mask;

        let dry64 = [f64::from(dry[0]), f64::from(dry[1])];
        let out = self.stage.process(dry64, drive, mix * bypass_w);
        [
            sanitize_sample(out[0] as f32),
            sanitize_sample(out[1] as f32),
        ]
    }
}

impl crate::effect::StereoEffect for RhythmicFilter {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        RhythmicFilter::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
    }

    #[inline]
    fn reset(&mut self) {
        RhythmicFilter::reset(self);
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.bypass.is_settled_for(bypassed) && (bypassed || self.stage.quiet())
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        RhythmicFilter::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn measure_svf_or_acid_db(mode: FilterMode, cutoff: f32, res: f32, freq: f64, sr: f64) -> f64 {
        let warmup = (sr * 0.15) as usize;
        let measure = (sr * 0.10) as usize;
        let mut svf = Svf::default();
        let mut acid = AcidLadder::default();
        let svf_c = SvfCoeffs::new(sr, f64::from(cutoff), res);
        let acid_c = AcidCoeffs::new(sr, f64::from(cutoff), res);
        let mut in_sq = 0.0;
        let mut out_sq = 0.0;
        // Small amplitude (0.02) stays in linear regime of AcidLadder soft-tanh so exact
        // small-signal transfer function matches within < 0.25 dB!
        let amp = 0.02;
        for i in 0..(warmup + measure) {
            let x = (TAU * freq * i as f64 / sr).sin() * amp;
            let y = if mode == FilterMode::AcidLowPass {
                acid.process_mono(x, acid_c)
            } else {
                svf.process_mono(x, svf_c, mode)
            };
            if i >= warmup {
                in_sq += x * x;
                out_sq += y * y;
            }
        }
        lin_to_db((out_sq / in_sq).sqrt())
    }

    #[test]
    fn svf_and_acid_ladder_analytical_response_matches_dsp_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for mode in [
                FilterMode::LowPass,
                FilterMode::BandPass,
                FilterMode::HighPass,
                FilterMode::AcidLowPass,
            ] {
                let cutoff = 1_000.0_f32;
                let res = 0.65_f32;
                for freq in [250.0, 1_000.0, 3_500.0] {
                    let predicted = filter_magnitude_db(mode, cutoff, res, freq, sr);
                    let measured = measure_svf_or_acid_db(mode, cutoff, res, freq, sr);
                    assert!(
                        (predicted - measured).abs() < 0.5,
                        "sr={sr} mode={mode:?} freq={freq}: predicted={predicted:.2} dB vs measured={measured:.2} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn parallel_mix_magnitude_captures_complex_phase_summation() {
        let sr = 48_000.0;
        // At mix = 0.0, response must be flat 0 dB everywhere.
        for freq in [100.0, 1_000.0, 8_000.0] {
            let db = filter_mix_magnitude_db(FilterMode::LowPass, 500.0, 0.5, 0.0, freq, sr);
            assert!(db.abs() < 1e-6, "mix=0 should be 0 dB, got {db}");
        }
        // At mix = 1.0, must match filter_magnitude_db exactly.
        let full = filter_mix_magnitude_db(FilterMode::AcidLowPass, 800.0, 0.7, 1.0, 800.0, sr);
        let base = filter_magnitude_db(FilterMode::AcidLowPass, 800.0, 0.7, 800.0, sr);
        assert!((full - base).abs() < 1e-6);

        // At mix = 0.5, verify against actual RhythmicFilter DSP!
        let mut rf = RhythmicFilter::new(sr);
        rf.set_parameters(FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz: 800.0,
            resonance: 0.3,
            drive: 0.0,
            mix: 0.5,
            ..FilterPatch::default()
        });
        rf.reset();
        let warmup = 4800;
        let measure = 4800;
        let freq = 800.0;
        let mut in_sq = 0.0;
        let mut out_sq = 0.0;
        for i in 0..(warmup + measure) {
            let x = (TAU * freq * i as f64 / sr).sin() as f32 * 0.2;
            let y = rf.process([x, x], false);
            if i >= warmup {
                in_sq += f64::from(x) * f64::from(x);
                out_sq += f64::from(y[0]) * f64::from(y[0]);
            }
        }
        let measured_db = lin_to_db((out_sq / in_sq).sqrt());
        let predicted_db = filter_mix_magnitude_db(FilterMode::LowPass, 800.0, 0.3, 0.5, freq, sr);
        assert!(
            (measured_db - predicted_db).abs() < 0.5,
            "parallel mix: measured={measured_db:.2} dB vs predicted={predicted_db:.2} dB"
        );
    }

    #[test]
    fn rhythmic_filter_envelope_and_mode_switches_are_bounded_and_clean() {
        let sr = 48_000.0;
        let bpm = 120.0;
        let mut steps = [0u8; crate::env::MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        let pat0 = CompiledFilterPattern {
            resolution: 16,
            length: 16,
            smooth_attack: false,
            steps,
        };
        let mut f = RhythmicFilter::new(sr);
        let patch = FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz: 250.0,
            resonance: 0.25,
            drive: 0.0,
            mix: 1.0,
            env_amount: 3.5,
            env_decay_ms: 80.0,
        };
        let mut peak_early = 0.0_f32;
        let mut peak_late = 0.0_f32;
        for i in 0..24_000 {
            if i % 64 == 0 {
                let pos = (i as f64) * bpm / (15.0 * sr);
                f.set_parameters_with_clock(patch, pat0, pos, Bpm::clamped(bpm));
            }
            let s = (TAU * 1500.0 * i as f64 / sr).sin() as f32 * 0.5;
            let y = f.process([s, s], false);
            assert!(y[0].is_finite() && y[0].abs() < 4.0);
            if (256..2000).contains(&i) {
                peak_early = peak_early.max(y[0].abs());
            } else if i >= 20_000 {
                peak_late = peak_late.max(y[0].abs());
            }
        }
        assert!(peak_early > peak_late * 3.0);

        // Mode transition LP -> AcidLowPass -> HighPass remains finite & bounded.
        for mode in [
            FilterMode::AcidLowPass,
            FilterMode::HighPass,
            FilterMode::BandPass,
        ] {
            f.set_parameters(FilterPatch { mode, ..patch });
            for i in 0..512 {
                let s = (TAU * 440.0 * i as f64 / sr).sin() as f32 * 0.4;
                let y = f.process([s, -s], false);
                assert!(y[0].is_finite() && y[1].is_finite() && y[0].abs() < 4.0);
            }
        }
    }

    #[test]
    fn acid_accent_math_spares_default_velocity_and_normalizes_by_full_range() {
        // Default Step.velocity (0.80) and sub-threshold velocities (<= 0.85) must NOT trigger accent.
        for vel in [0.0, 0.5, 0.64, 0.80, ACID_ACCENT_THRESHOLD] {
            assert_eq!(acid_accent_amount(vel), 0.0);
            assert_eq!(
                acid_filter_decay_ms(FilterMode::AcidLowPass, 260.0, 3.0, vel as f32),
                260.0
            );
            let m = filter_velocity_mod(FilterMode::AcidLowPass, vel, 1.0, 3.0, 0.6);
            assert_eq!(m.cutoff_octaves, 0.0);
            assert!((m.resonance - 0.6).abs() < 1e-6);
        }
        // Accented velocity (> 0.85, e.g. 0.92 and 1.0) snaps decay shorter and boosts cutoff + res.
        assert!((acid_accent_amount(1.0) - 1.0).abs() < 1e-6);
        let mid = acid_accent_amount(0.925);
        assert!((mid - 0.5).abs() < 1e-6);
        let snapped = acid_filter_decay_ms(FilterMode::AcidLowPass, 260.0, 3.0, 1.0);
        assert!((snapped - 260.0 * 0.48).abs() < 1e-4);
        // Short decay must never be lengthened by the 42 ms floor.
        assert_eq!(
            acid_filter_decay_ms(FilterMode::AcidLowPass, 25.0, 3.0, 1.0),
            25.0
        );
        // Resonance boost scales continuously across the full FilterVelAmount range (0..=4.0),
        // without saturating early below ACID_FILTER_VEL_MAX.
        let at_32 = filter_velocity_mod(FilterMode::AcidLowPass, 1.0, 1.0, 3.2, 0.5);
        let at_40 = filter_velocity_mod(FilterMode::AcidLowPass, 1.0, 1.0, 4.0, 0.5);
        assert!(at_32.resonance > 0.5);
        assert!(
            at_40.resonance > at_32.resonance + 0.02,
            "4.0 must boost resonance more than 3.2 (at_32={}, at_40={})",
            at_32.resonance,
            at_40.resonance
        );
        assert!((at_40.resonance - 0.64).abs() < 1e-5);
        // Standard LowPass responds smoothly across full 0..=1 velocity without altering resonance.
        let lp = filter_velocity_mod(FilterMode::LowPass, 0.5, 1.0, 2.0, 0.4);
        assert!((lp.cutoff_octaves - 1.25).abs() < 1e-6);
        assert!((lp.resonance - 0.4).abs() < 1e-6);
        // Non-finite inputs sanitize safely.
        let nan_mod = filter_velocity_mod(
            FilterMode::AcidLowPass,
            f64::NAN,
            f64::NAN,
            f32::NAN,
            f32::NAN,
        );
        assert_eq!(nan_mod.cutoff_octaves, 0.0);
        assert_eq!(nan_mod.resonance, 0.0);
    }

    #[test]
    fn low_pass_6_matches_one_pole_transfer_and_crossfades_cleanly() {
        let sr = 48_000.0;
        let fc = 1_000.0_f32;
        // Exact SPOT parity between `filter_transfer(LowPass6)` and `TptOnePoleLpf::magnitude`.
        for &f in &[50.0, 250.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0] {
            let m_filt = filter_magnitude(FilterMode::LowPass6, fc, 0.8, f, sr);
            let m_1p = TptOnePoleLpf::magnitude(f64::from(fc), f, sr);
            assert!(
                (m_filt - m_1p).abs() < 1e-12,
                "f={f}: filter_magnitude={m_filt} != TptOnePoleLpf={m_1p}"
            );
        }
        // -3.01 dB at cutoff, ~-6 dB/oct gentler than 2-pole LowPass (-12 dB/oct) at 4*fc.
        let at_fc_db = filter_magnitude_db(FilterMode::LowPass6, fc, 0.0, 1_000.0, sr);
        assert!((at_fc_db + 3.0103).abs() < 0.05, "at_fc_db={at_fc_db}");
        let lp6_4k = filter_magnitude_db(FilterMode::LowPass6, fc, 0.0, 4_000.0, sr);
        let lp12_4k = filter_magnitude_db(FilterMode::LowPass, fc, 0.0, 4_000.0, sr);
        assert!(
            lp6_4k > lp12_4k + 9.0,
            "1-pole LP 6dB must be much gentler at 4*fc than 2-pole LP: lp6={lp6_4k:.2} lp12={lp12_4k:.2}"
        );

        // RhythmicFilter processes LowPass6 accurately and crossfades click-free with all sibling modes.
        let mut rf = RhythmicFilter::new(sr);
        let p_lp6 = FilterPatch {
            mode: FilterMode::LowPass6,
            cutoff_hz: 1_000.0,
            resonance: 0.5,
            drive: 0.0,
            mix: 1.0,
            ..FilterPatch::default()
        };
        rf.set_parameters(p_lp6);
        for other in [
            FilterMode::LowPass,
            FilterMode::AcidLowPass,
            FilterMode::HighPass,
            FilterMode::BandPass,
            FilterMode::LowPass6,
        ] {
            rf.set_parameters(FilterPatch {
                mode: other,
                ..p_lp6
            });
            for i in 0..1_200 {
                let x = (std::f64::consts::TAU * 440.0 * i as f64 / sr).sin() as f32 * 0.5;
                let y = rf.process([x, x], false);
                assert!(y[0].is_finite() && y[1].is_finite());
                assert!(y[0].abs() < 2.5 && y[1].abs() < 2.5);
            }
        }
    }

    #[test]
    fn filter_transfers_and_rhythmic_filter_sanitize_nan_parameters() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for mode in [
                FilterMode::LowPass,
                FilterMode::HighPass,
                FilterMode::BandPass,
                FilterMode::AcidLowPass,
                FilterMode::LowPass6,
            ] {
                let (re, im) = filter_transfer(mode, f32::NAN, f32::NAN, f64::NAN, sr);
                assert!(re.is_finite() && im.is_finite(), "sr={sr} mode={mode:?}");
                let mag_db =
                    filter_mix_magnitude_db(mode, f32::NAN, f32::NAN, f32::NAN, 1_000.0, sr);
                assert!(mag_db.is_finite(), "sr={sr} mode={mode:?}");
            }

            let mut rf = RhythmicFilter::new(sr);
            rf.set_parameters(FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz: f32::NAN,
                resonance: f32::NAN,
                drive: f32::NAN,
                mix: f32::NAN,
                env_amount: f32::NAN,
                env_decay_ms: f32::NAN,
            });
            for _ in 0..128 {
                let y = rf.process([0.5, -0.5], false);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
        }
    }

    #[test]
    fn rhythmic_filter_keeps_resonant_headroom_retunes_only_what_moves_and_passes_dry_once_bypassed(
    ) {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            // 1. High-resonance LowPass sine at cutoff exceeds +12 dBFS (> 4.0) without clipping
            //    and matches analytical filter_magnitude_db across all sample rates.
            let mut rf = RhythmicFilter::new(sr);
            let patch = FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_000.0,
                resonance: 0.95,
                drive: 0.0,
                mix: 1.0,
                env_amount: 0.0,
                ..FilterPatch::default()
            };
            rf.set_parameters(patch);

            let warmup = (sr * 0.12) as usize;
            let measure = (sr * 0.05) as usize;
            let mut in_sq = 0.0_f64;
            let mut out_sq = 0.0_f64;
            let mut peak = 0.0_f32;
            for i in 0..(warmup + measure) {
                let x = (TAU * 1_000.0 * i as f64 / sr).sin() as f32 * 0.7;
                let y = rf.process([x, -x], false);
                assert!(y[0].is_finite() && y[1].is_finite());
                if i >= warmup {
                    peak = peak.max(y[0].abs()).max(y[1].abs());
                    in_sq += f64::from(x) * f64::from(x);
                    out_sq += f64::from(y[0]) * f64::from(y[0]);
                }
            }
            assert!(
                peak > 4.5,
                "sr={sr}: expected unclipped resonant peak > 4.5, got {peak}"
            );
            let measured_db = lin_to_db((out_sq / in_sq).sqrt());
            let expected_db = filter_magnitude_db(FilterMode::LowPass, 1_000.0, 0.95, 1_000.0, sr);
            assert!(
                (measured_db - expected_db).abs() < 0.5,
                "sr={sr}: resonant gain measured={measured_db:.2} dB vs predicted={expected_db:.2} dB"
            );

            // 2. Static settled parameters incur zero redundant coefficient recomputations,
            //    even when set_parameters is re-called every control block.
            let recomputes_after_steady = rf.stage.retunes();
            for i in 0..2048 {
                if i % 64 == 0 {
                    rf.set_parameters(patch);
                }
                let _ = rf.process([0.2, -0.2], false);
            }
            assert_eq!(
                rf.stage.retunes(),
                recomputes_after_steady,
                "sr={sr}: static settled filter must not recompute coefficients"
            );

            // 3. Once the bypass has faded, what comes in goes out as it came.
            for _ in 0..((sr * 0.03) as usize) {
                let _ = rf.process([0.3, -0.3], true);
            }
            for i in 0..512 {
                let x = (TAU * 1_000.0 * i as f64 / sr).sin() as f32 * 0.7;
                assert_eq!(rf.process([x, -x], true), [x, -x], "sr={sr} frame {i}");
            }
        }
    }

    /// How much of a tone a filter passed over `frames` from `from`, as the ratio of what
    /// went out to what came in.
    fn passed(heard: &[(f64, f64)], from: usize, frames: usize) -> f64 {
        let (inward, outward) = heard[from..from + frames]
            .iter()
            .fold((0.0, 0.0), |(i, o), (x, y)| (i + x * x, o + y * y));
        (outward / inward).sqrt()
    }

    #[test]
    fn the_mixer_filter_cutoff_glides_in_octaves_across_sample_rates() {
        let probe_hz = 2_530.0;
        let (start_hz, target_hz) = (200.0_f32, 8_000.0_f32);
        let resonance = 0.25;
        let tau_s = f64::from(GLIDE_MS) / 1_000.0;
        let patch = |cutoff_hz| FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz,
            resonance,
            drive: 0.0,
            mix: 1.0,
            env_amount: 0.0,
            ..FilterPatch::default()
        };
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut rf = RhythmicFilter::new(sr);
            rf.set_parameters(patch(start_hz));
            let mut heard = Vec::new();
            let play = |rf: &mut RhythmicFilter, heard: &mut Vec<(f64, f64)>, frames: usize| {
                for _ in 0..frames {
                    let n = heard.len();
                    let x = ((TAU * probe_hz * n as f64 / sr).sin() * 0.1) as f32;
                    heard.push((f64::from(x), f64::from(rf.process([x, x], false)[0])));
                }
            };
            let rested = (sr * 0.1) as usize;
            play(&mut rf, &mut heard, rested);
            let period = sr / probe_hz;
            let periods = |count: f64| (period * count).round() as usize;
            let at_start = lin_to_db(passed(&heard, rested - periods(40.0), periods(40.0)));
            let expected =
                filter_magnitude_db(FilterMode::LowPass, start_hz, resonance, probe_hz, sr);
            assert!(
                (at_start - expected).abs() < 0.5,
                "sr={sr}: {at_start:.2} dB at rest where {expected:.2} dB is"
            );

            rf.set_parameters(patch(target_hz));
            let recomputes_before = rf.stage.retunes();
            play(&mut rf, &mut heard, (sr * 0.2) as usize);

            // In the time constant times ln 2 it is half the octaves of the way: around
            // that time, a tone is passed as if by the geometric mean of the two.
            let half_way = (tau_s * 2.0_f64.ln() * sr) as usize;
            let window = periods(2.0);
            let around = rested + half_way - window / 2;
            let measured = lin_to_db(passed(&heard, around, window));
            let power: f64 = (0..window)
                .map(|k| {
                    let t = (around - rested + k) as f64 / sr;
                    let travelled = 1.0 - (-t / tau_s).exp();
                    let cutoff =
                        f64::from(start_hz) * f64::from(target_hz / start_hz).powf(travelled);
                    let db = filter_magnitude_db(
                        FilterMode::LowPass,
                        cutoff as f32,
                        resonance,
                        probe_hz,
                        sr,
                    );
                    10.0_f64.powf(db / 10.0)
                })
                .sum::<f64>()
                / window as f64;
            let expected = 10.0 * power.log10();
            assert!(
                (measured - expected).abs() < 1.5,
                "sr={sr}: {measured:.2} dB half-way where a glide in octaves gives {expected:.2} dB"
            );

            // It arrives, and then is not tuned again.
            let end = heard.len();
            let at_end = lin_to_db(passed(&heard, end - periods(100.0), periods(100.0)));
            let expected =
                filter_magnitude_db(FilterMode::LowPass, target_hz, resonance, probe_hz, sr);
            assert!(
                (at_end - expected).abs() < 0.25,
                "sr={sr}: {at_end:.2} dB arrived where {expected:.2} dB is"
            );
            assert!(rf.stage.retunes() > recomputes_before);
            let settled = rf.stage.retunes();
            play(&mut rf, &mut heard, 1_024);
            assert_eq!(rf.stage.retunes(), settled);
        }
    }

    const SR: f64 = 48_000.0;

    /// What a stage gives of a steady level once it rests in `mode`.
    fn rested(mode: FilterMode) -> f64 {
        let mut stage = FilterStage::new(SR, mode, 1_000.0, 0.5);
        let mut last = 0.0;
        for _ in 0..4_000 {
            last = stage.process([0.5; 2], 0.3, 1.0)[0];
        }
        last
    }

    /// The largest step from one frame to the next while a stage resting in `from`, given
    /// a steady level, is taken through `changes`: each a mode and the frames it is then
    /// run for.
    fn largest_step(from: FilterMode, changes: &[(FilterMode, usize)]) -> f64 {
        let mut stage = FilterStage::new(SR, from, 1_000.0, 0.5);
        let mut last = 0.0;
        for _ in 0..4_000 {
            last = stage.process([0.5; 2], 0.3, 1.0)[0];
        }
        let mut largest = 0.0_f64;
        for &(mode, frames) in changes {
            stage.set_mode(mode);
            for _ in 0..frames {
                let next = stage.process([0.5; 2], 0.3, 1.0)[0];
                largest = largest.max((next - last).abs());
                last = next;
            }
        }
        largest
    }

    #[test]
    fn a_change_of_mode_is_crossed_over_to_however_soon_another_follows() {
        let levels = FilterMode::ALL.map(rested);
        let apart = levels
            .iter()
            .flat_map(|a| levels.iter().map(move |b| (a - b).abs()))
            .fold(0.0, f64::max);
        assert!(apart > 0.3, "the modes differ: {levels:?}");
        // No one frame carries more than a small share of the way between two modes.
        let gentle = apart * 0.08;
        let half = (0.005 * SR) as usize;

        for (from, at_from) in FilterMode::ALL.into_iter().zip(levels) {
            for (to, at_to) in FilterMode::ALL.into_iter().zip(levels) {
                if from == to {
                    continue;
                }
                let once = largest_step(from, &[(to, 4_000)]);
                assert!(once < gentle, "{from:?} to {to:?}: {once} of {apart}");
                // Half a crossover in, it is sent back.
                let back = largest_step(from, &[(to, half), (from, 4_000)]);
                assert!(
                    back < gentle,
                    "{from:?} to {to:?} and back: {back} of {apart}"
                );
                // It arrives.
                let mut stage = FilterStage::new(SR, from, 1_000.0, 0.5);
                for _ in 0..4_000 {
                    stage.process([0.5; 2], 0.3, 1.0);
                }
                stage.set_mode(to);
                let mut last = 0.0;
                for _ in 0..8_000 {
                    last = stage.process([0.5; 2], 0.3, 1.0)[0];
                }
                assert!(
                    (last - at_to).abs() < 1e-9,
                    "{from:?} to {to:?}: {last} where {at_to} is ({at_from} before)"
                );
            }
        }

        // Several in quick succession.
        let on = [
            (FilterMode::HighPass, half),
            (FilterMode::AcidLowPass, half),
            (FilterMode::LowPass6, half),
            (FilterMode::BandPass, half),
            (FilterMode::LowPass, 8_000),
        ];
        let step = largest_step(FilterMode::LowPass, &on);
        assert!(step < gentle, "{step} of {apart}");
    }

    #[test]
    fn with_no_mix_what_comes_in_goes_out_as_it_came() {
        let mut stage = FilterStage::new(SR, FilterMode::AcidLowPass, 300.0, 0.9);
        for n in 0..4_000 {
            if n == 1_000 {
                stage.set_mode(FilterMode::HighPass);
            }
            let x = (TAU * 220.0 * n as f64 / SR).sin() * 1.7;
            let input = [x, -0.5 * x];
            assert_eq!(stage.process(input, 1.0, 0.0), input, "frame {n}");
        }
    }

    /// Runs a tone at `hz` through `stage` for `frames`, returning what came in and what
    /// went out.
    fn tone(stage: &mut FilterStage, hz: f64, frames: usize) -> Vec<(f64, f64)> {
        (0..frames)
            .map(|n| {
                let x = (TAU * hz * n as f64 / SR).sin() * 0.05;
                (x, stage.process([x; 2], 0.0, 1.0)[0])
            })
            .collect()
    }

    #[test]
    fn every_filter_in_the_path_or_waiting_for_it_is_tuned_where_the_stage_is() {
        let mut stage = FilterStage::new(SR, FilterMode::AcidLowPass, 200.0, 0.0);
        tone(&mut stage, 1_000.0, 4_000);
        stage.set_mode(FilterMode::LowPass6);
        tone(&mut stage, 1_000.0, 24);
        // Retuned while it crosses, both are opened: a tone well below the cutoff
        // passes whole through the crossing.
        stage.tune(8_000.0, 0.0);
        let crossing = tone(&mut stage, 1_000.0, 960);
        for from in (48..crossing.len()).step_by(48) {
            let through = passed(&crossing, from - 48, 48);
            assert!(through > 0.85, "{through} passed at frame {from}");
        }
        // A third mode asked for while it crosses waits, and comes in tuned.
        stage.set_mode(FilterMode::HighPass);
        let heard = tone(&mut stage, 4_000.0, 16_000);
        let measured = lin_to_db(passed(&heard, 16_000 - 4_800, 4_800));
        let expected = filter_magnitude_db(FilterMode::HighPass, 8_000.0, 0.0, 4_000.0, SR);
        assert!(
            (measured - expected).abs() < 0.5,
            "{measured:.2} dB where {expected:.2} dB is"
        );
    }

    /// A stage in `mode` that rings at a low cutoff with a high resonance.
    fn ringing(mode: FilterMode) -> FilterStage {
        let mut stage = FilterStage::new(SR, mode, 150.0, 0.95);
        for n in 0..2_000 {
            let x = if n % 400 < 200 { 0.5 } else { -0.5 };
            stage.process([x; 2], 0.0, 1.0);
        }
        stage
    }

    #[test]
    fn a_settled_stage_keeps_its_sound_and_a_cleared_one_drops_it() {
        let mut settled = ringing(FilterMode::LowPass);
        let mut always = ringing(FilterMode::BandPass);
        settled.set_mode(FilterMode::BandPass);
        settled.settle();
        let mut kept = 0.0_f64;
        for n in 0..2_000 {
            let heard = settled.process([0.0; 2], 0.0, 1.0);
            assert_eq!(heard, always.process([0.0; 2], 0.0, 1.0), "frame {n}");
            kept = kept.max(heard[0].abs());
        }
        assert!(kept > 0.01, "the ring went on: {kept}");

        let mut cleared = ringing(FilterMode::AcidLowPass);
        cleared.clear();
        assert_eq!(cleared.mode(), FilterMode::AcidLowPass);
        for n in 0..2_000 {
            assert_eq!(cleared.process([0.0; 2], 0.0, 1.0), [0.0; 2], "frame {n}");
        }
    }

    #[test]
    fn a_crossing_moves_on_through_silence_as_if_it_had_been_played() {
        let mut played = FilterStage::new(SR, FilterMode::LowPass, 1_000.0, 0.3);
        let mut slept = played;
        for stage in [&mut played, &mut slept] {
            stage.set_mode(FilterMode::AcidLowPass);
        }
        for _ in 0..60 {
            played.process([0.0; 2], 0.0, 1.0);
        }
        slept.advance_silent(60);
        let woken = |stage: &mut FilterStage| tone(stage, 1_000.0, 400);
        for (n, (a, b)) in woken(&mut played).iter().zip(woken(&mut slept)).enumerate() {
            assert!(
                (a.1 - b.1).abs() < 1e-9,
                "frame {n}: {} against {}",
                a.1,
                b.1
            );
        }
    }

    #[test]
    fn a_stage_is_quiet_once_its_path_is_whatever_a_filter_that_left_it_holds() {
        let mut stage = ringing(FilterMode::AcidLowPass);
        assert!(!stage.quiet());
        stage.set_mode(FilterMode::LowPass);
        stage.settle();
        for _ in 0..48 {
            stage.process([0.0; 2], 0.0, 1.0);
        }
        assert!(stage.quiet());
    }
}
