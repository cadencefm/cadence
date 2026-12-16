//! Zero-delay-feedback (TPT/ZDF) multi-mode State Variable Filter (`Svf`),
//! 4-pole nonlinear TB-303 Acid Ladder (`AcidLadder`, unified `k = 3.85`),
//! exact complex frequency responses (including parallel dry/wet mix), and the filter
//! stage built on them: [`FilterStage`] is the one signal path, which the mixer's
//! [`RhythmicFilter`] and a voice's filter module each run.

use crate::biquad::{prewarped_freq_ratio, TptOnePoleLpf};
use crate::bounds::{self, at_end_stop, End};
use crate::env::{CompiledFilterPattern, RhythmicEnv};
use crate::fade::{
    crossed, BypassFader, BypassStep, Crossing, Crossover, Weight, TAIL_SILENCE_FLOOR,
};
use crate::finite::{flush_denormal, sanitize_clamp, sanitize_frame, sanitize_sample};
use crate::gain::mix_stereo;
use crate::level::lin_to_db;
use crate::rate::{
    clamp_freq_hz, control_stride_last_tick, control_stride_mask, sanitize_sample_rate,
};
use crate::saturate::SoftClipCoeffs;
use crate::smooth::{one_pole_coeff_ms, LogSmoother, Pace, Smoother, GLIDE_MS};
use crate::tempo::Bpm;
use std::f64::consts::PI;
use std::ops::RangeInclusive;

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

impl FilterPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        mode: FilterMode::LowPass,
        cutoff_hz: 1600.0,
        resonance: 0.35,
        drive: 0.0,
        mix: 1.0,
        env_amount: 0.0,
        env_decay_ms: RhythmicEnv::DEFAULT_DECAY_MS,
    };
}

impl Default for FilterPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The lowest cutoff a filter is tuned to, in hertz: the bottom of what is heard.
pub const LOWEST_CUTOFF_HZ: f64 = 20.0;

/// Where a response is drawn for a cutoff that is not a number, in hertz.
const DRAWN_CUTOFF_HZ: f64 = 1_000.0;

/// A resonance held to the range a filter takes, and none where it is not a number.
#[inline]
fn resonance_within(resonance: f32) -> f32 {
    let (none, most) = bounds::RESONANCE.into_inner();
    sanitize_clamp(resonance, none, most, none)
}

/// How far `freq_hz` is above a cutoff, as the ratio of the two warped as a filter at
/// `sample_rate` hears them.
#[inline]
fn warped(cutoff_hz: f32, freq_hz: f64, sample_rate: f64) -> f64 {
    prewarped_freq_ratio(
        f64::from(cutoff_hz),
        freq_hz,
        LOWEST_CUTOFF_HZ,
        DRAWN_CUTOFF_HZ,
        sample_rate,
    )
}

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

/// How far a filter's cutoff is moved from where it is set, in octaves, and the
/// resonance it is tuned to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub octaves: f64,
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
) -> Tuning {
    let vel = crate::finite::sanitize_unit(velocity);
    let env = crate::finite::sanitize_unit(filter_envelope);
    let vel_amt = if filter_vel_amount.is_finite() {
        f64::from(filter_vel_amount)
    } else {
        0.0
    };
    let base_res = resonance_within(base_resonance);
    if mode == FilterMode::AcidLowPass && vel_amt > 0.0 {
        let accent = acid_accent_amount(vel);
        let wow = env * (1.35 - 0.35 * env) + 0.18;
        let knob = (vel_amt / ACID_FILTER_VEL_MAX).clamp(0.0, 1.0);
        let boost = (accent * knob * (0.28 + 0.72 * env) * 0.14) as f32;
        Tuning {
            octaves: accent * vel_amt * wow,
            resonance: resonance_within(base_res + boost),
        }
    } else {
        let octaves = if vel_amt != 0.0 {
            vel * vel_amt * (env + 0.25)
        } else {
            0.0
        };
        Tuning {
            octaves,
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
        let res = f64::from(resonance_within(resonance));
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
    fn step_channel_all(
        ic1: &mut f64,
        ic2: &mut f64,
        input: f64,
        coeff: SvfCoeffs,
    ) -> (f64, f64, f64) {
        let x = sanitize_sample(input);
        let v3 = x - *ic2;
        let band = coeff.a1 * *ic1 + coeff.a2 * v3;
        let low = *ic2 + coeff.a2 * *ic1 + coeff.a3 * v3;
        *ic1 = flush_denormal(2.0 * band - *ic1);
        *ic2 = flush_denormal(2.0 * low - *ic2);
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
    fn step_channel(
        ic1: &mut f64,
        ic2: &mut f64,
        input: f64,
        coeff: SvfCoeffs,
        mode: FilterMode,
    ) -> f64 {
        let (low, band, high) = Self::step_channel_all(ic1, ic2, input, coeff);
        Self::select_mode(mode, low, band, high)
    }

    #[inline]
    pub fn process_mono(&mut self, input: f64, coeff: SvfCoeffs, mode: FilterMode) -> f64 {
        Self::step_channel(&mut self.ic1[0], &mut self.ic2[0], input, coeff, mode)
    }

    #[inline]
    pub fn process_stereo(
        &mut self,
        input: [f64; 2],
        coeff: SvfCoeffs,
        mode: FilterMode,
    ) -> [f64; 2] {
        let ([ic1_l, ic1_r], [ic2_l, ic2_r]) = (&mut self.ic1, &mut self.ic2);
        [
            Self::step_channel(ic1_l, ic2_l, input[0], coeff, mode),
            Self::step_channel(ic1_r, ic2_r, input[1], coeff, mode),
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
        let ([ic1_l, ic1_r], [ic2_l, ic2_r]) = (&mut self.ic1, &mut self.ic2);
        let (l0, b0, h0) = Self::step_channel_all(ic1_l, ic2_l, input[0], coeff);
        let (l1, b1, h1) = Self::step_channel_all(ic1_r, ic2_r, input[1], coeff);
        ([l0, l1], [b0, b1], [h0, h1])
    }

    /// Whether both integrator states on both channels have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.ic1.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR)
            && self.ic2.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR)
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
        let res = f64::from(resonance_within(resonance));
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
    fn step_channel(st: &mut [f64; 4], input: f64, coeff: AcidCoeffs) -> f64 {
        let x = sanitize_sample(input);
        let g = coeff.g_big;
        let om = 1.0 - g;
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
        Self::step_channel(&mut self.s[0], input, coeff)
    }

    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2], coeff: AcidCoeffs) -> [f64; 2] {
        let [s_l, s_r] = &mut self.s;
        [
            Self::step_channel(s_l, input[0], coeff),
            Self::step_channel(s_r, input[1], coeff),
        ]
    }

    /// Whether all 4 stages on both channels have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.s
            .iter()
            .flatten()
            .all(|v| v.abs() < TAIL_SILENCE_FLOOR)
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
    let u = warped(cutoff_hz, freq_hz, sample_rate);
    let res = f64::from(resonance_within(resonance));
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
    let u = warped(cutoff_hz, freq_hz, sample_rate);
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
    let u = warped(cutoff_hz, freq_hz, sample_rate);
    let res = f64::from(resonance_within(resonance));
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

/// What the frames of a stage run until something more is asked of it: decided where a
/// mode, a tuning or the amounts are asked for, and as a change ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Path {
    /// A change of mode or an end-stop crossfade is under way: every frame works out
    /// where each is.
    Moving,
    /// At rest in the path in this mode, with no drive and all of it heard: the filter
    /// alone.
    Filter(FilterMode),
    /// At rest in the path in this mode, driven or mixed with what came in.
    Shaped(FilterMode),
    /// At rest out of the path, with no drive and all of it heard: what comes in goes
    /// out, while the filter of this mode goes on hearing it.
    Out(FilterMode),
    /// At rest out of the path, driven or mixed with what came in, while the filter of
    /// this mode goes on hearing what it would be given.
    OutShaped(FilterMode),
}

/// What a stage's settings ask for, before anything moves its cutoff or its resonance.
/// Whether the stage is out of the path is decided from this and nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asked {
    /// The cutoff its setting is at, gliding as a setting glides.
    pub cutoff_hz: f64,
    /// The resonance its setting is at.
    pub resonance: f32,
    /// Whether anything moves the cutoff or the resonance: an envelope's amount, key
    /// tracking, a cable or any other modulation in force.
    pub moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stops {
    cutoff_hz: [f32; 2],
    resonance: [f32; 2],
}

/// The ranges a stage's settings are asked for within, whose ends take it out of the
/// path: the top of the cutoff's for a low-pass, its bottom for a high-pass, and for a
/// resonant mode the bottom of the resonance's as well.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndStops(Option<Stops>);

impl EndStops {
    /// No end stops: the stage stays in the path at every setting.
    pub const NONE: Self = Self(None);

    pub fn of(cutoff_hz: RangeInclusive<f32>, resonance: RangeInclusive<f32>) -> Self {
        Self(Some(Stops {
            cutoff_hz: [*cutoff_hz.start(), *cutoff_hz.end()],
            resonance: [*resonance.start(), *resonance.end()],
        }))
    }

    /// Whether `asked` takes a stage in `mode` out of the path: its cutoff at the end of
    /// its range that asks the mode for nothing, its resonance, where the mode has one,
    /// at the bottom of its range, and nothing moving either.
    fn leave(self, mode: FilterMode, asked: Asked) -> bool {
        let Some(stops) = self.0 else {
            return false;
        };
        let [lowest, highest] = stops.cutoff_hz;
        let cutoffs = lowest..=highest;
        let cut = match mode {
            FilterMode::LowPass | FilterMode::AcidLowPass | FilterMode::LowPass6 => {
                at_end_stop(&cutoffs, End::Top, asked.cutoff_hz)
            }
            FilterMode::HighPass => at_end_stop(&cutoffs, End::Bottom, asked.cutoff_hz),
            FilterMode::BandPass => false,
        };
        let [least, most] = stops.resonance;
        let resonant = mode != FilterMode::LowPass6;
        let unresonant = || at_end_stop(&(least..=most), End::Bottom, f64::from(asked.resonance));
        !asked.moved && cut && (!resonant || unresonant())
    }
}

/// Where one filter of a stage is tuned.
#[derive(Clone, Copy, Debug)]
struct Tuned {
    cutoff_hz: f64,
    resonance: f32,
}

impl Tuned {
    /// Whether it is tuned exactly where `other` is.
    #[inline]
    fn is(self, other: Self) -> bool {
        self.cutoff_hz.to_bits() == other.cutoff_hz.to_bits()
            && self.resonance.to_bits() == other.resonance.to_bits()
    }
}

/// The path a filter puts one stereo sound through: driven into a soft clip as hard as
/// it is asked, filtered in its mode, and mixed with the sound that came in.
///
/// The mixer's [`RhythmicFilter`] and a voice's filter module each run one. Each tunes
/// it to the cutoff it has arrived at, with the [`Tuning`] of each mode: how far
/// whatever moves the cutoff moves it in that mode, and the resonance. A change of mode
/// is crossed over to, as a drive crosses over to another circuit. Each filter is tuned
/// for the mode it plays, so one that leaves the path is heard as it was until it has
/// gone; one that comes into it, by a change of mode or one that was waiting, starts
/// holding nothing.
///
/// Nothing is in the path that a setting does not ask for: the soft clip only as far
/// as the drive asks, and the acid ladder's own saturation, which is part of the sound
/// of that mode and is chosen with it. A stage whose [`EndStops`] take it out of the
/// path crossfades smoothly between filtered and dry over [`GLIDE_MS`] while its filter
/// goes on hearing what passes, so entering or leaving an end stop never steps in a
/// single sample, as a [`HighCut`](crate::high_cut::HighCut) does at the top of its
/// range. With no mix, what comes in goes out as it came. Nothing is allocated.
#[derive(Clone, Copy, Debug)]
pub struct FilterStage {
    sample_rate: f64,
    mode: Crossover<FilterMode>,
    /// The ranges whose ends take it out of the path, or [`EndStops::NONE`].
    ends: EndStops,
    /// What its settings last asked for.
    asked: Asked,
    /// How far the stage is out of the path (`0.0` in path, `1.0` dry pass-through).
    open: Weight,
    /// The topologies the last frame ran, as bits.
    in_path: u8,
    svf: Svf,
    acid: AcidLadder,
    one_pole: TptOnePoleLpf,
    svf_coeffs: SvfCoeffs,
    acid_coeffs: AcidCoeffs,
    /// The mode the state-variable filter plays, or last played.
    svf_mode: FilterMode,
    /// Where each topology is tuned (`[StateVariable, Ladder, OnePole]`).
    tuned: [Tuned; 3],
    /// The drive the shape below was worked out for, as bits.
    shaped_by: u64,
    shape: SoftClipCoeffs,
    /// The share of the filtered sound in what goes out.
    mix: f64,
    /// What the next frame runs.
    path: Path,
}

impl FilterStage {
    /// A stage at `sample_rate` in `mode`, tuned to `cutoff_hz` and `resonance` in every
    /// mode as [`Self::tune`] tunes it, with end-stop bypass rules `ends`, and holding no
    /// sound. A cutoff that is not a number is the lowest.
    pub fn new(
        sample_rate: f64,
        mode: FilterMode,
        cutoff_hz: f64,
        resonance: f32,
        ends: EndStops,
    ) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let lowest = LOWEST_CUTOFF_HZ;
        let bottom = Tuned {
            cutoff_hz: lowest,
            resonance: 0.0,
        };
        let asked = Asked {
            cutoff_hz,
            resonance,
            moved: false,
        };
        let open_at = if ends.leave(mode, asked) { 1.0 } else { 0.0 };
        let mut stage = Self {
            sample_rate,
            mode: Crossover::new(mode, sample_rate),
            ends,
            asked,
            open: Weight::new(open_at, GLIDE_MS, sample_rate),
            in_path: Topology::of(mode).bit(),
            svf: Svf::default(),
            acid: AcidLadder::default(),
            one_pole: TptOnePoleLpf::new(sample_rate, lowest),
            svf_coeffs: SvfCoeffs::new(sample_rate, lowest, 0.0),
            acid_coeffs: AcidCoeffs::new(sample_rate, lowest, 0.0),
            svf_mode: if Topology::of(mode) == Topology::StateVariable {
                mode
            } else {
                FilterMode::LowPass
            },
            tuned: [bottom; 3],
            shaped_by: 0.0_f64.to_bits(),
            shape: SoftClipCoeffs::BYPASS,
            mix: 1.0,
            path: Path::Moving,
        };
        stage.tune_filters(cutoff_hz, |_| Tuning {
            octaves: 0.0,
            resonance,
        });
        stage.decide();
        stage
    }

    /// The mode it rests in or is on its way to: the last one asked for.
    #[inline]
    pub fn mode(&self) -> FilterMode {
        self.mode.target()
    }

    /// Asks for `mode`, which is crossed over to.
    #[inline]
    pub fn set_mode(&mut self, mode: FilterMode) {
        if Topology::of(mode) == Topology::StateVariable {
            self.svf_mode = mode;
        }
        self.mode.set(mode);
        self.decide();
    }

    /// Drives what comes in from `0.0` to `1.0`, and gives out `mix` of the filtered
    /// sound with the rest of what came in. A new stage is not driven and gives out
    /// all of it.
    #[inline]
    pub fn set_amounts(&mut self, drive: f64, mix: f64) {
        if drive.to_bits() == self.shaped_by && mix.to_bits() == self.mix.to_bits() {
            return;
        }
        if drive.to_bits() != self.shaped_by {
            self.shaped_by = drive.to_bits();
            self.shape = SoftClipCoeffs::new(drive);
        }
        self.mix = mix;
        self.decide();
    }

    /// Decides what the next frames run: while a mode crosses over or the end-stop
    /// crossfade is settling, every frame works it out; at rest, a frame runs the filter
    /// of its mode, in the path or out of it, and drives and mixes only as far as it is
    /// asked. The filters at rest are the path; one that comes into it starts holding
    /// nothing.
    #[inline]
    fn decide(&mut self) {
        let mode = self.mode.target();
        self.open
            .set_target(if self.leaves(mode) { 1.0 } else { 0.0 });
        if !self.mode.is_settled() || !self.open.is_settled() {
            self.path = Path::Moving;
            return;
        }
        let plain = self.plain();
        self.take_path(Topology::of(mode).bit());
        self.path = match (self.open.current() >= 1.0, plain) {
            (true, true) => Path::Out(mode),
            (true, false) => Path::OutShaped(mode),
            (false, true) => Path::Filter(mode),
            (false, false) => Path::Shaped(mode),
        };
    }

    /// Whether it is asked for no drive and all of what it gives: out of the path, what
    /// comes in goes out untouched.
    #[inline]
    fn plain(&self) -> bool {
        f64::from_bits(self.shaped_by) == 0.0 && self.mix == 1.0
    }

    /// Whether what its settings ask for takes it out of the path in `mode`.
    #[inline]
    fn leaves(&self, mode: FilterMode) -> bool {
        self.ends.leave(mode, self.asked)
    }

    /// Whether it rests out of the path: what goes out is what comes in, driven and
    /// mixed as asked.
    #[inline]
    fn is_out_of_path(&self) -> bool {
        matches!(self.path, Path::Out(_) | Path::OutShaped(_))
    }

    #[inline]
    fn tuned_for(&self, topology: Topology) -> Tuned {
        match topology {
            Topology::StateVariable => self.tuned[0],
            Topology::Ladder => self.tuned[1],
            Topology::OnePole => self.tuned[2],
        }
    }

    #[inline]
    fn set_tuned(&mut self, topology: Topology, tuned: Tuned) {
        match topology {
            Topology::StateVariable => self.tuned[0] = tuned,
            Topology::Ladder => self.tuned[1] = tuned,
            Topology::OnePole => self.tuned[2] = tuned,
        }
    }

    /// Tunes each filter topology's coefficients without touching end-stop state.
    #[inline]
    fn tune_filters(&mut self, base_hz: f64, tuning: impl Fn(FilterMode) -> Tuning) {
        for topology in Topology::ALL {
            let Tuning { octaves, resonance } = tuning(self.played_by(topology));
            let was = self.tuned_for(topology);
            let resonance = resonance_within(resonance);
            let now = match self.reach(base_hz, octaves) {
                Some(cutoff_hz) => Tuned {
                    cutoff_hz,
                    resonance,
                },
                None => Tuned { resonance, ..was },
            };
            if now.is(was) {
                continue;
            }
            self.set_tuned(topology, now);
            if self.in_path & topology.bit() != 0 {
                self.retune(topology);
            }
        }
    }

    /// Tunes each filter to the cutoff `asked` is at with the [`Tuning`] `tuning` gives for
    /// the mode it plays: the state-variable filter, which plays three, for the one it
    /// plays last.
    /// A cutoff past either end of what the stage can be tuned to, from
    /// [`LOWEST_CUTOFF_HZ`] to the highest its rate carries as [`clamp_freq_hz`] holds a
    /// frequency, is that end however far past it is; one that is not a number leaves
    /// the cutoff where it is. A resonance is held to [`bounds::RESONANCE`], and one
    /// that is not a number is none. A filter whose cutoff and resonance have not moved
    /// is not worked out again. Whether the stage is out of the path is decided from what
    /// is `asked`, as its [`EndStops`] say.
    #[inline]
    pub fn tune(&mut self, asked: Asked, tuning: impl Fn(FilterMode) -> Tuning) {
        self.tune_filters(asked.cutoff_hz, tuning);
        if asked != self.asked {
            self.asked = asked;
            self.decide();
        }
    }

    /// The mode a topology plays, or would play were it in the path.
    #[inline]
    fn played_by(&self, topology: Topology) -> FilterMode {
        match topology {
            Topology::StateVariable => self.svf_mode,
            Topology::Ladder => FilterMode::AcidLowPass,
            Topology::OnePole => FilterMode::LowPass6,
        }
    }

    /// The cutoff `base_hz` moved by `octaves` comes to, within what the stage can be
    /// tuned to; nothing where either is not a number, or where the one is past the top
    /// as far as the other is past the bottom.
    #[inline]
    fn reach(&self, base_hz: f64, octaves: f64) -> Option<f64> {
        if base_hz.is_nan() {
            return None;
        }
        // In octaves above one hertz, where no cutoff overflows. A base of no hertz or
        // less is as far below the bottom as there is.
        let above = base_hz.max(0.0).log2() + octaves;
        if above.is_nan() {
            return None;
        }
        Some(clamp_freq_hz(
            above.exp2(),
            LOWEST_CUTOFF_HZ,
            self.sample_rate,
            LOWEST_CUTOFF_HZ,
        ))
    }

    /// Works out the coefficients of one topology for where it is tuned.
    #[inline]
    fn retune(&mut self, topology: Topology) {
        let sample_rate = self.sample_rate;
        let Tuned {
            cutoff_hz,
            resonance,
            ..
        } = self.tuned_for(topology);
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
    /// holding nothing, tuned where it was last tuned for its mode.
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

    /// Is at once in the last mode asked for and settled in or out of the path. The
    /// filter of that mode goes on with the sound it holds if it was in the path, and
    /// comes in holding nothing if it was not; the sound of a filter that leaves the path
    /// is no longer heard. So what is heard can step: call it only where nothing has been
    /// heard yet, or together with [`Self::clear`], as [`Self::reset`] does.
    #[inline]
    pub fn settle(&mut self) {
        self.mode.settle();
        let mode = self.mode.target();
        self.open.snap(if self.leaves(mode) { 1.0 } else { 0.0 });
        self.decide();
    }

    /// Forgets the sound it holds, and stays where it is set.
    #[inline]
    pub fn clear(&mut self) {
        for topology in Topology::ALL {
            self.empty(topology);
        }
    }

    /// Is at once in the last mode asked for, in the path or out of it, and forgets the
    /// sound it holds.
    #[inline]
    pub fn reset(&mut self) {
        self.settle();
        self.clear();
    }

    /// One frame through it, driven and mixed as [`Self::set_amounts`] asks.
    #[inline]
    pub fn process(&mut self, input: [f64; 2]) -> [f64; 2] {
        match self.path {
            Path::Filter(mode) => self.through(mode, input),
            Path::Shaped(mode) => {
                let filtered = self.through(mode, self.driven(input));
                mix_stereo(input, filtered, self.mix)
            }
            Path::Out(mode) => {
                self.through(mode, input);
                input
            }
            Path::OutShaped(mode) => {
                let driven = self.driven(input);
                self.through(mode, driven);
                mix_stereo(input, driven, self.mix)
            }
            Path::Moving => self.moving(input),
        }
    }

    /// One frame while a mode crosses over or the end-stop crossfade is settling. Once
    /// both settle, the next frames run the path that rest decides.
    #[inline]
    fn moving(&mut self, input: [f64; 2]) -> [f64; 2] {
        let crossing = self.mode.step();
        self.take_path(Topology::run_by(crossing));
        let open = self.open.step();
        let driven = self.driven(input);
        let filtered = match crossing {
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
                [
                    crossed(left[0], reached[0], share),
                    crossed(left[1], reached[1], share),
                ]
            }
        };
        if self.mode.is_settled() && self.open.is_settled() {
            self.decide();
        }
        // Out of the path, a stage with nothing to shape keeps nothing of what passes.
        let out = if self.plain() { input } else { driven };
        let wet = if open >= 1.0 {
            out
        } else if open <= 0.0 {
            filtered
        } else {
            mix_stereo(filtered, out, open)
        };
        if self.plain() {
            wet
        } else {
            mix_stereo(input, wet, self.mix)
        }
    }

    /// The sound driven into the soft clip.
    #[inline]
    fn driven(&self, input: [f64; 2]) -> [f64; 2] {
        [self.shape.shape(input[0]), self.shape.shape(input[1])]
    }

    /// The sound through the filter of one mode. Each arm names its mode, so each runs
    /// the one output it gives.
    #[inline]
    fn through(&mut self, mode: FilterMode, driven: [f64; 2]) -> [f64; 2] {
        let coeffs = self.svf_coeffs;
        match mode {
            FilterMode::LowPass => self.svf.process_stereo(driven, coeffs, FilterMode::LowPass),
            FilterMode::BandPass => self
                .svf
                .process_stereo(driven, coeffs, FilterMode::BandPass),
            FilterMode::HighPass => self
                .svf
                .process_stereo(driven, coeffs, FilterMode::HighPass),
            FilterMode::AcidLowPass => self.acid.process_stereo(driven, self.acid_coeffs),
            FilterMode::LowPass6 => self.one_pole.process_stereo(driven),
        }
    }

    /// Moves a change of mode and any end-stop crossfade on by `frames`, as that many
    /// frames of silence through a stage that holds nothing would.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        self.mode.advance_silent(frames);
        self.open.advance_silent(frames);
        self.decide();
    }

    /// Whether the filters in its path hold nothing that would still be heard: out of
    /// the path at rest, what its filter holds is not heard.
    #[inline]
    pub fn quiet(&self) -> bool {
        self.is_out_of_path()
            || Topology::ALL
                .into_iter()
                .all(|topology| self.in_path & topology.bit() == 0 || self.holds_nothing(topology))
    }
}

/// Where a mixer filter's settings glide to, each held to its range.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aim {
    mode: FilterMode,
    cutoff_hz: f64,
    resonance: f64,
    drive: f64,
    mix: f64,
    env_amount: f64,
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
    env_amount: Smoother,
    /// Where its settings were last set to glide to.
    aim: Option<Aim>,
    last_pace: Pace,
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
            stage: FilterStage::new(
                sr,
                default.mode,
                cutoff_hz,
                default.resonance,
                EndStops::of(bounds::CUTOFF_HZ, bounds::RESONANCE),
            ),
            cutoff: LogSmoother::new(cutoff_hz, LOWEST_CUTOFF_HZ),
            cutoff_coeff: one_pole_coeff_ms(GLIDE_MS, sr),
            resonance: Smoother::new(f64::from(default.resonance), GLIDE_MS, sr),
            drive: Smoother::new(f64::from(default.drive), GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            env: RhythmicEnv::new(sr),
            env_amount: Smoother::new(f64::from(default.env_amount), GLIDE_MS, sr),
            aim: None,
            last_pace: Pace::Glide,
            ctrl_count: 0,
            ctrl_mask: control_stride_mask(sr, RETUNE_HZ),
            has_processed: false,
        };
        f.set_parameters(default);
        f
    }

    pub fn reset(&mut self) {
        self.env.reset();
        self.cutoff.snap_to_target();
        self.resonance.snap(self.resonance.target());
        self.drive.snap(self.drive.target());
        self.mix.snap(self.mix.target());
        self.env_amount.snap(self.env_amount.target());
        self.bypass.reset();
        self.last_pace = Pace::Glide;
        self.has_processed = false;
        self.ctrl_count = 0;
        self.retune(0.0);
        self.stage.reset();
    }

    fn set_parameters_common(&mut self, patch: FilterPatch, pace: Pace, force_snap: bool) {
        let def = FilterPatch::default();
        let (fc_lo, fc_hi) = bounds::CUTOFF_HZ.into_inner();
        let (res_lo, res_hi) = bounds::RESONANCE.into_inner();
        let (drv_lo, drv_hi) = bounds::DRIVE.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let (amt_lo, amt_hi) = bounds::ENV_AMOUNT_OCTAVES.into_inner();
        let fc = sanitize_clamp(
            f64::from(patch.cutoff_hz),
            f64::from(fc_lo),
            f64::from(fc_hi),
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
        let aim = Some(Aim {
            mode: patch.mode,
            cutoff_hz: fc,
            resonance: res,
            drive: drv,
            mix,
            env_amount: amt,
        });
        if !force_snap
            && self.has_processed
            && aim == self.aim
            && (matches!(pace, Pace::Ramp(_)) || self.last_pace == Pace::Glide)
        {
            return;
        }
        self.aim = aim;
        self.last_pace = if force_snap || !self.has_processed {
            Pace::Glide
        } else {
            pace
        };
        self.stage.set_mode(patch.mode);

        if !force_snap && self.has_processed {
            self.cutoff.aim(fc, pace);
            self.resonance.aim(res, pace);
            self.drive.aim(drv, pace);
            self.mix.aim(mix, pace);
            self.env_amount.aim(amt, pace);
        } else {
            self.cutoff.snap(fc);
            self.resonance.snap(res);
            self.drive.snap(drv);
            self.mix.snap(mix);
            self.env_amount.snap(amt);
            self.retune(self.env.current());
            self.stage.settle();
            if force_snap {
                self.has_processed = true;
            }
        }
    }

    /// Snap all continuous parameters and mode/end-stop transitions immediately to `patch`
    /// and mark the filter initialized without disturbing the rhythmic envelope clock.
    pub fn snap_parameters(&mut self, patch: FilterPatch) {
        self.set_parameters_common(patch, Pace::Glide, true);
    }

    pub fn set_parameters(&mut self, patch: FilterPatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Update parameters at `pace` with a neutral rhythmic envelope; mode switches and
    /// end-stop crossfades stay on their crossfade / glide.
    pub fn set_parameters_paced(&mut self, patch: FilterPatch, pace: Pace) {
        self.set_parameters_common(patch, pace, false);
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
        self.set_parameters_with_clock_paced(patch, compiled, song_pos, bpm, Pace::Glide);
    }

    /// Update parameters at `pace` together with a compiled rhythmic pattern and transport
    /// clock; mode switches and end-stop crossfades stay on their crossfade / glide.
    pub fn set_parameters_with_clock_paced(
        &mut self,
        patch: FilterPatch,
        compiled: CompiledFilterPattern,
        song_pos: f64,
        bpm: Bpm,
        pace: Pace,
    ) {
        self.set_parameters_common(patch, pace, false);
        self.env
            .sync_song_pos(compiled, patch.env_decay_ms, song_pos, bpm);
    }

    /// Tunes the stage to the cutoff as far as it has come, swept by the envelope at
    /// `env_level` as far as the envelope's amount says: an amount in force moves it.
    #[inline]
    fn retune(&mut self, env_level: f64) {
        let resonance = self.resonance.current() as f32;
        let amount = self.env_amount.current();
        let asked = Asked {
            cutoff_hz: self.cutoff.current(),
            resonance,
            moved: amount != 0.0,
        };
        let tuning = Tuning {
            octaves: env_level * amount,
            resonance,
        };
        self.stage.tune(asked, |_| tuning);
    }

    #[inline]
    fn advance_smoothers_and_env(&mut self, frames: usize) -> f64 {
        let env_level = self.env.advance_silent(frames);
        self.cutoff.advance_silent(self.cutoff_coeff, frames);
        self.resonance.advance_silent(frames);
        self.drive.advance_silent(frames);
        self.mix.advance_silent(frames);
        self.env_amount.advance_silent(frames);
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

        let env_level = self.env.next_sample();
        self.cutoff.step(self.cutoff_coeff);
        self.resonance.next();
        let drive = self.drive.next();
        let mix = self.mix.next();
        self.env_amount.next();

        if self.ctrl_count == 0 {
            self.retune(env_level);
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(1) & self.ctrl_mask;

        let dry64 = [f64::from(dry[0]), f64::from(dry[1])];
        self.stage.set_amounts(drive, mix * bypass_w);
        let out = self.stage.process(dry64);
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
            assert_eq!(m.octaves, 0.0);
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
        assert!((lp.octaves - 1.25).abs() < 1e-6);
        assert!((lp.resonance - 0.4).abs() < 1e-6);
        // Non-finite inputs sanitize safely.
        let nan_mod = filter_velocity_mod(
            FilterMode::AcidLowPass,
            f64::NAN,
            f64::NAN,
            f32::NAN,
            f32::NAN,
        );
        assert_eq!(nan_mod.octaves, 0.0);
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
    fn rhythmic_filter_keeps_resonant_headroom_hears_settings_sent_again_as_once_and_passes_dry_once_bypassed(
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

            // 2. The same settings sent again with every block are heard as if sent once.
            let set = || {
                let mut filter = RhythmicFilter::new(sr);
                filter.set_parameters(patch);
                filter
            };
            let (mut again, mut once) = (set(), set());
            for i in 0..2048 {
                if i % 64 == 0 {
                    again.set_parameters(patch);
                }
                let x = (TAU * 700.0 * i as f64 / sr).sin() as f32 * 0.4;
                assert_eq!(
                    again.process([x, -x], false),
                    once.process([x, -x], false),
                    "sr={sr} frame {i}"
                );
            }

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
    fn the_mixer_filter_cutoff_glides_in_octaves_with_a_time_constant_of_four_milliseconds() {
        let probe_hz = 2_530.0;
        let (start_hz, target_hz) = (200.0_f32, 8_000.0_f32);
        let resonance = 0.25;
        let tau_s = 0.004;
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

            // It arrives.
            let end = heard.len();
            let at_end = lin_to_db(passed(&heard, end - periods(100.0), periods(100.0)));
            let expected =
                filter_magnitude_db(FilterMode::LowPass, target_hz, resonance, probe_hz, sr);
            assert!(
                (at_end - expected).abs() < 0.25,
                "sr={sr}: {at_end:.2} dB arrived where {expected:.2} dB is"
            );
        }
    }

    #[test]
    fn the_mixer_filter_is_a_stage_tuned_six_thousand_times_a_second_to_its_gliding_cutoff() {
        // Six thousand times a second, to the nearest whole power of two of frames.
        for (sr, every) in [
            (44_100.0, 8),
            (48_000.0, 8),
            (96_000.0, 16),
            (192_000.0, 32),
        ] {
            let patch = |cutoff_hz| FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz,
                resonance: 0.5,
                drive: 0.0,
                mix: 1.0,
                env_amount: 0.0,
                ..FilterPatch::default()
            };
            let mut mixer = RhythmicFilter::new(sr);
            mixer.set_parameters(patch(200.0));
            // A stage tuned to a cutoff that glides to where it is set in octaves, in the
            // one glide time every setting glides in.
            let mut stage = FilterStage::new(sr, FilterMode::LowPass, 200.0, 0.5, EndStops::NONE);
            let mut cutoff = LogSmoother::new(200.0, LOWEST_CUTOFF_HZ);
            let glide = one_pole_coeff_ms(GLIDE_MS, sr);
            let rest = every * 64;
            for n in 0..rest + (sr * 0.05) as usize {
                if n == rest {
                    mixer.set_parameters(patch(8_000.0));
                    cutoff.set_target(8_000.0);
                }
                let x = (TAU * 1_000.0 * n as f64 / sr).sin() as f32 * 0.3;
                let heard = mixer.process([x, x], false);
                cutoff.step(glide);
                if n % every == 0 {
                    stage.tune(
                        Asked {
                            cutoff_hz: cutoff.current(),
                            resonance: 0.5,
                            moved: false,
                        },
                        |_| Tuning {
                            octaves: 0.0,
                            resonance: 0.5,
                        },
                    );
                }
                let tuned = stage.process([f64::from(x); 2]);
                assert_eq!(heard[0], tuned[0] as f32, "sr={sr} frame {n}");
            }
        }
    }

    /// A pattern of four hits a bar, the loudest on the beat.
    fn four_hits() -> CompiledFilterPattern {
        let mut steps = [0u8; crate::env::MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        steps[4] = 90;
        steps[8] = 127;
        steps[12] = 60;
        CompiledFilterPattern {
            resolution: 16,
            length: 16,
            smooth_attack: false,
            steps,
        }
    }

    #[test]
    fn the_mixer_filter_is_swept_by_its_envelope_times_the_octaves_set_which_glide() {
        let (pattern, bpm) = (four_hits(), Bpm::clamped(120.0));
        let patch = |env_amount| FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz: 900.0,
            resonance: 0.5,
            drive: 0.0,
            mix: 1.0,
            env_amount,
            env_decay_ms: 1_500.0,
        };
        // No sweep, then two octaves of it, then none again.
        let amount = |n: usize| match n {
            0..12_000 => 0.0,
            12_000..30_000 => 2.0,
            _ => 0.0,
        };
        let mut mixer = RhythmicFilter::new(SR);
        // By hand: a stage tuned eight frames apart to the cutoff, swept by an envelope
        // that keeps time with the song whatever the amount, times the amount gliding
        // in the one glide time.
        let mut stage = FilterStage::new(SR, FilterMode::LowPass, 900.0, 0.5, EndStops::NONE);
        let mut env = RhythmicEnv::new(SR);
        env.set_pattern(
            CompiledFilterPattern::neutral(),
            RhythmicEnv::DEFAULT_DECAY_MS,
        );
        let mut octaves = Smoother::new(0.0, GLIDE_MS, SR);
        let mut cutoff = LogSmoother::new(
            f64::from(FilterPatch::default().cutoff_hz),
            LOWEST_CUTOFF_HZ,
        );
        cutoff.snap(900.0);
        let glide = one_pole_coeff_ms(GLIDE_MS, SR);
        for n in 0..40_000 {
            if n % 64 == 0 {
                let at = n as f64 * 120.0 / (15.0 * SR);
                mixer.set_parameters_with_clock(patch(amount(n)), pattern, at, bpm);
                env.sync_song_pos(pattern, 1_500.0, at, bpm);
                if n == 0 {
                    octaves.snap(f64::from(amount(n)));
                } else {
                    octaves.set_target(f64::from(amount(n)));
                }
            }
            let x = (TAU * 1_200.0 * n as f64 / SR).sin() * 0.3;
            let heard = mixer.process([x as f32; 2], false);
            let level = env.next_sample();
            cutoff.step(glide);
            octaves.next();
            if n % 8 == 0 {
                let swept = Tuning {
                    octaves: level * octaves.current(),
                    resonance: 0.5,
                };
                stage.tune(
                    Asked {
                        cutoff_hz: cutoff.current(),
                        resonance: 0.5,
                        moved: octaves.current() != 0.0,
                    },
                    |_| swept,
                );
            }
            let tuned = stage.process([f64::from(x as f32); 2]);
            assert_eq!(heard[0], tuned[0] as f32, "frame {n}");
        }
    }

    #[test]
    fn a_mixer_filter_asleep_while_its_bypass_fades_is_where_as_many_frames_heard_leave_it() {
        let patch = FilterPatch {
            mode: FilterMode::HighPass,
            cutoff_hz: 2_000.0,
            ..FilterPatch::default()
        };
        // Holding nothing, passed by or not, then asleep for `frames` with its bypass
        // asked the other way, and woken with a tone.
        for was_bypassed in [false, true] {
            for frames in [1, 20, 40, 64] {
                let made = || {
                    let mut filter = RhythmicFilter::new(SR);
                    filter.set_parameters(patch);
                    for _ in 0..4_800 {
                        filter.process([0.0; 2], was_bypassed);
                    }
                    filter
                };
                let (mut heard, mut slept) = (made(), made());
                let bypassed = !was_bypassed;
                for _ in 0..frames {
                    heard.process([0.0; 2], bypassed);
                }
                slept.advance_silent_frames(frames, bypassed);
                for n in 0..200 {
                    let x = (TAU * 300.0 * n as f64 / SR).sin() as f32 * 0.5;
                    let (a, b) = (
                        heard.process([x; 2], bypassed),
                        slept.process([x; 2], bypassed),
                    );
                    assert!(
                        (a[0] - b[0]).abs() < 1e-6,
                        "{frames} frames, bypassed {bypassed}, frame {n}: {} against {}",
                        a[0],
                        b[0]
                    );
                }
            }
        }
    }

    #[test]
    fn a_change_of_resonance_alone_is_heard() {
        let resonant = |stage: &mut FilterStage, resonance| {
            stage.tune(
                Asked {
                    cutoff_hz: 1_000.0,
                    resonance,
                    moved: false,
                },
                |_| Tuning {
                    octaves: 0.0,
                    resonance,
                },
            );
        };
        let mut moved = FilterStage::new(SR, FilterMode::LowPass, 1_000.0, 0.2, EndStops::NONE);
        let mut made = FilterStage::new(SR, FilterMode::LowPass, 1_000.0, 0.9, EndStops::NONE);
        let mut left = FilterStage::new(SR, FilterMode::LowPass, 1_000.0, 0.2, EndStops::NONE);
        resonant(&mut moved, 0.9);
        let (moved, made, left) = (
            tone(&mut moved, 1_000.0, 2_400),
            tone(&mut made, 1_000.0, 2_400),
            tone(&mut left, 1_000.0, 2_400),
        );
        assert!(moved == made, "heard as one made with it");
        assert!(moved != left, "not as one left alone");
    }

    #[test]
    fn the_highest_cutoff_of_a_stage_is_the_share_of_its_rate_the_rate_names() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let top = (sr * crate::rate::NYQUIST_SAFE_RATIO) as f32;
            let mut stage = FilterStage::new(sr, FilterMode::HighPass, 1e12, 0.0, EndStops::NONE);
            let probe = sr * 0.3;
            let heard = passed_db(&mut stage, probe, sr);
            let at_top = filter_magnitude_db(FilterMode::HighPass, top, 0.0, probe, sr);
            assert!(
                (heard - at_top).abs() < 0.02,
                "at {sr}: {heard:.3} dB where {at_top:.3} dB is"
            );
        }
    }

    /// A bright stereo sound at `sr`: a tone a little under the top of what the rate
    /// carries on the left, and one at a quarter of that on the right.
    fn bright(sr: f64, n: usize) -> [f64; 2] {
        let top = sr * 0.4;
        let at = |hz: f64| (TAU * hz * n as f64 / sr).sin();
        [0.7 * at(top), -0.4 * at(top / 4.0)]
    }

    /// The ranges a filter module's settings are asked for within.
    fn ends() -> EndStops {
        EndStops::of(20.0..=20_000.0, 0.0..=0.95)
    }

    #[test]
    fn a_stage_is_out_of_the_path_only_where_its_settings_stand_at_their_end_stops() {
        for sr in [24_000.0, 44_100.0, 96_000.0] {
            let input: Vec<[f64; 2]> = (0..2_400).map(|n| bright(sr, n)).collect();
            let through = |mode, asked: Asked, ends: EndStops| {
                let mut stage = FilterStage::new(sr, mode, asked.cutoff_hz, asked.resonance, ends);
                stage.tune(asked, |_| Tuning {
                    octaves: 0.0,
                    resonance: asked.resonance,
                });
                stage.settle();
                let out: Vec<[f64; 2]> = input.iter().map(|&x| stage.process(x)).collect();
                (out == input, stage.is_out_of_path())
            };
            let asked = |cutoff_hz, resonance, moved| Asked {
                cutoff_hz,
                resonance,
                moved,
            };
            let low_passes = [
                FilterMode::LowPass,
                FilterMode::AcidLowPass,
                FilterMode::LowPass6,
            ];
            for mode in low_passes {
                // At the top, or past it, with no resonance and nothing moving it, what
                // comes in goes out.
                for hz in [20_000.0, 1e9] {
                    let out = through(mode, asked(hz, 0.0, false), ends());
                    assert_eq!(out, (true, true), "{mode:?} at {hz} Hz and {sr}");
                }
                // A hair under the top, moved by anything, or with EndStops::NONE (even
                // at infinity), it filters.
                for (asked, ends) in [
                    (asked(19_999.0, 0.0, false), ends()),
                    (asked(20_000.0, 0.0, true), ends()),
                    (asked(20_000.0, 0.0, false), EndStops::NONE),
                    (asked(f64::INFINITY, 0.0, false), EndStops::NONE),
                ] {
                    let out = through(mode, asked, ends);
                    assert_eq!(out, (false, false), "{mode:?}, {asked:?}, {sr}");
                }
            }
            // A resonance a hair over the bottom keeps a resonant low-pass in the path;
            // the one-pole has none to ask for.
            for mode in [FilterMode::LowPass, FilterMode::AcidLowPass] {
                let out = through(mode, asked(20_000.0, 1e-6, false), ends());
                assert_eq!(out, (false, false), "{mode:?} at {sr}");
            }
            let out = through(FilterMode::LowPass6, asked(20_000.0, 0.5, false), ends());
            assert_eq!(out, (true, true), "the one-pole at {sr}");
            // A high-pass leaves at the bottom (unless EndStops::NONE); a band-pass never does.
            let out = through(FilterMode::HighPass, asked(20.0, 0.0, false), ends());
            assert_eq!(out, (true, true), "a high-pass at {sr}");
            let out = through(
                FilterMode::HighPass,
                asked(f64::NEG_INFINITY, 0.0, false),
                EndStops::NONE,
            );
            assert_eq!(
                out,
                (false, false),
                "a high-pass with EndStops::NONE at {sr}"
            );
            let out = through(FilterMode::HighPass, asked(20.001, 0.0, false), ends());
            assert_eq!(out, (false, false), "a high-pass at {sr}");
            let out = through(FilterMode::BandPass, asked(20_000.0, 0.0, false), ends());
            assert_eq!(out, (false, false), "a band-pass at {sr}");
        }
    }

    #[test]
    fn coming_into_the_path_or_leaving_it_crossfades_without_a_click_and_keeps_the_filter_warm() {
        // 1. High-pass 200 -> 20 -> 200 Hz on 55 Hz and 30 Hz sines across 44.1 / 48 / 96 kHz:
        //    must never produce a single-sample jump (a 1-sample hard switch jumps 50x-434x).
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let glide = one_pole_coeff_ms(GLIDE_MS, sr);
            for tone_hz in [30.0_f64, 55.0] {
                let normal_step = TAU * tone_hz / sr;
                let mut stage = FilterStage::new(sr, FilterMode::HighPass, 200.0, 0.0, ends());
                let mut cutoff = LogSmoother::new_clamped(200.0, 20.0, 20_000.0);
                let warm = (sr * 0.1) as usize;
                let leg = (sr * 0.2) as usize;
                let mut last = 0.0_f64;
                let mut max_step = 0.0_f64;
                let mut went_out = false;
                let mut came_in = false;
                for n in 0..warm + leg * 2 {
                    if n == warm {
                        cutoff.set_target(20.0);
                    } else if n == warm + leg {
                        cutoff.set_target(200.0);
                    }
                    let hz = cutoff.step(glide);
                    stage.tune(
                        Asked {
                            cutoff_hz: hz,
                            resonance: 0.0,
                            moved: false,
                        },
                        |_| Tuning {
                            octaves: 0.0,
                            resonance: 0.0,
                        },
                    );
                    let x = (TAU * tone_hz * n as f64 / sr).sin();
                    let y = stage.process([x, -x])[0];
                    if n > warm {
                        max_step = max_step.max((y - last).abs());
                    }
                    if n == warm + leg - 1 {
                        assert!(stage.is_out_of_path(), "sr={sr}: HPF never settled out");
                        assert_eq!(y, x, "sr={sr}: HPF out of path must pass dry");
                        went_out = true;
                    }
                    if n == warm + leg * 2 - 1 {
                        assert!(!stage.is_out_of_path(), "sr={sr}: HPF never returned");
                        came_in = true;
                    }
                    last = y;
                }
                assert!(went_out && came_in);
                assert!(
                    max_step < normal_step * 4.0,
                    "sr={sr} {tone_hz} Hz HPF: max step {max_step} ({:.1}x normal {normal_step})",
                    max_step / normal_step
                );
            }

            // 2. Low-pass modes (LP, AcidLP, LP6) 10 kHz -> 20 kHz -> 10 kHz on 15 kHz sine
            //    and white noise: smooth crossfade with zero single-sample discontinuity,
            //    and warm filter state matching EndStops::NONE once settled back in path.
            for mode in [
                FilterMode::LowPass,
                FilterMode::AcidLowPass,
                FilterMode::LowPass6,
            ] {
                let mut leaves = FilterStage::new(sr, mode, 10_000.0, 0.0, ends());
                let mut stays = FilterStage::new(sr, mode, 10_000.0, 0.0, EndStops::NONE);
                let mut cutoff = LogSmoother::new_clamped(10_000.0, 20.0, 20_000.0);
                let warm = (sr * 0.1) as usize;
                let leg = (sr * 0.25) as usize;
                let (mut prev_x, mut prev_r, mut prev_y) = (0.0_f64, 0.0_f64, 0.0_f64);
                let mut max_excess = 0.0_f64;
                for n in 0..warm + leg * 2 {
                    if n == warm {
                        cutoff.set_target(20_000.0);
                    } else if n == warm + leg {
                        cutoff.set_target(10_000.0);
                    }
                    let hz = cutoff.step(glide);
                    let asked = Asked {
                        cutoff_hz: hz,
                        resonance: 0.0,
                        moved: false,
                    };
                    let tuning = |_| Tuning {
                        octaves: 0.0,
                        resonance: 0.0,
                    };
                    leaves.tune(asked, tuning);
                    stays.tune(asked, tuning);
                    let x = (TAU * 15_000.0 * n as f64 / sr).sin();
                    let y = leaves.process([x, -x])[0];
                    let r = stays.process([x, -x])[0];
                    if n > warm {
                        let step_y = (y - prev_y).abs();
                        let bound = (x - prev_x).abs().max((r - prev_r).abs());
                        max_excess = max_excess.max(step_y - bound);
                    }
                    if n == warm + leg - 1 {
                        assert!(leaves.is_out_of_path());
                        assert_eq!(y, x);
                    }
                    if n == warm + leg * 2 - 1 {
                        assert!(!leaves.is_out_of_path());
                        assert_eq!(
                            y.to_bits(),
                            r.to_bits(),
                            "sr={sr} {mode:?}: warm filter must match EndStops::NONE once settled"
                        );
                    }
                    (prev_x, prev_r, prev_y) = (x, r, y);
                }
                assert!(
                    max_excess < 0.03,
                    "sr={sr} {mode:?}: 15 kHz excess single-sample step {max_excess}"
                );

                // White noise transition check: effective blend weight moves smoothly.
                let mut leaves = FilterStage::new(sr, mode, 10_000.0, 0.0, ends());
                let mut stays = FilterStage::new(sr, mode, 10_000.0, 0.0, EndStops::NONE);
                let mut cutoff = LogSmoother::new_clamped(10_000.0, 20.0, 20_000.0);
                let mut rng = crate::noise::XorShift32::new(77);
                let mut last: Option<(usize, f64)> = None;
                let mut max_rate = 0.0_f64;
                for n in 0..warm + leg * 2 {
                    if n == warm {
                        cutoff.set_target(20_000.0);
                    } else if n == warm + leg {
                        cutoff.set_target(10_000.0);
                    }
                    let hz = cutoff.step(glide);
                    let asked = Asked {
                        cutoff_hz: hz,
                        resonance: 0.0,
                        moved: false,
                    };
                    let tuning = |_| Tuning {
                        octaves: 0.0,
                        resonance: 0.0,
                    };
                    leaves.tune(asked, tuning);
                    stays.tune(asked, tuning);
                    let x = rng.next_bipolar_f64();
                    let y = leaves.process([x, x])[0];
                    let r = stays.process([x, x])[0];
                    let span = x - r;
                    if n >= warm && span.abs() > 0.1 {
                        let w = (y - r) / span;
                        assert!(
                            (-1e-6..=1.0 + 1e-6).contains(&w),
                            "sr={sr} {mode:?} frame {n}: w={w}"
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
                    "sr={sr} {mode:?}: white-noise crossfade weight jumped at {max_rate}/sample"
                );
            }

            // 3. RhythmicFilter HPF 200 -> 20 -> 200 Hz on 55 Hz sine across sample rates.
            let normal_step = TAU * 55.0 / sr;
            let mut rf = RhythmicFilter::new(sr);
            let hpf = |cutoff_hz| FilterPatch {
                mode: FilterMode::HighPass,
                cutoff_hz,
                resonance: 0.0,
                drive: 0.0,
                mix: 1.0,
                env_amount: 0.0,
                ..FilterPatch::default()
            };
            rf.set_parameters(hpf(200.0));
            let warm = (sr * 0.1) as usize;
            let leg = (sr * 0.2) as usize;
            let mut last = 0.0_f64;
            let mut max_step = 0.0_f64;
            for n in 0..warm + leg * 2 {
                if n == warm {
                    rf.set_parameters(hpf(20.0));
                } else if n == warm + leg {
                    rf.set_parameters(hpf(200.0));
                }
                let x = (TAU * 55.0 * n as f64 / sr).sin() as f32;
                let y = f64::from(rf.process([x, x], false)[0]);
                if n > warm {
                    max_step = max_step.max((y - last).abs());
                }
                last = y;
            }
            assert!(
                max_step < normal_step * 4.0,
                "sr={sr}: RhythmicFilter HPF 55 Hz max step {max_step} ({:.1}x normal {normal_step})",
                max_step / normal_step
            );
        }
    }

    #[test]
    fn an_envelope_however_shallow_sweeps_the_mixer_filter() {
        let mut steps = [0u8; crate::env::MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        steps[4] = 90;
        let pattern = CompiledFilterPattern {
            resolution: 16,
            length: 16,
            smooth_attack: false,
            steps,
        };
        let swept = |env_amount| {
            let mut filter = RhythmicFilter::new(SR);
            let patch = FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz: 900.0,
                resonance: 0.5,
                drive: 0.0,
                mix: 1.0,
                env_amount,
                env_decay_ms: 80.0,
            };
            (0..9_600)
                .map(|i| {
                    if i % 64 == 0 {
                        let at = f64::from(i) * 120.0 / (15.0 * SR);
                        filter.set_parameters_with_clock(patch, pattern, at, Bpm::clamped(120.0));
                    }
                    let x = (TAU * 1_000.0 * f64::from(i) / SR).sin() as f32 * 0.3;
                    filter.process([x, x], false)[0]
                })
                .collect::<Vec<_>>()
        };
        let still = swept(0.0);
        for octaves in [5e-5, -5e-5, 0.01] {
            assert_ne!(swept(octaves), still, "{octaves} octaves");
        }
    }

    #[test]
    fn the_mixer_filter_holds_nothing_once_its_bypass_has_faded() {
        let mut filter = RhythmicFilter::new(SR);
        filter.set_parameters(FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz: 150.0,
            resonance: 0.95,
            drive: 0.0,
            mix: 1.0,
            ..FilterPatch::default()
        });
        for n in 0..2_000 {
            let x = if n % 400 < 200 { 0.5 } else { -0.5 };
            filter.process([x; 2], false);
        }
        // Passed by while it rings, and let in again: silence comes out as silence.
        let mut rang = 0.0_f32;
        for _ in 0..((SR * 0.03) as usize) {
            rang = rang.max(filter.process([0.0; 2], true)[0].abs());
        }
        assert!(rang > 0.01, "it rang as it left: {rang}");
        for n in 0..4_800 {
            assert_eq!(filter.process([0.0; 2], false), [0.0; 2], "frame {n}");
        }
    }

    const SR: f64 = 48_000.0;

    /// What a stage gives of a steady level once it rests in `mode`.
    fn rested(mode: FilterMode) -> f64 {
        let mut stage = FilterStage::new(SR, mode, 1_000.0, 0.5, EndStops::NONE);
        stage.set_amounts(0.3, 1.0);
        let mut last = 0.0;
        for _ in 0..4_000 {
            last = stage.process([0.5; 2])[0];
        }
        last
    }

    /// The largest step from one frame to the next while a stage resting in `from`, given
    /// a steady level, is taken through `changes`: each a mode and the frames it is then
    /// run for.
    fn largest_step(from: FilterMode, changes: &[(FilterMode, usize)]) -> f64 {
        let mut stage = FilterStage::new(SR, from, 1_000.0, 0.5, EndStops::NONE);
        stage.set_amounts(0.3, 1.0);
        let mut last = 0.0;
        for _ in 0..4_000 {
            last = stage.process([0.5; 2])[0];
        }
        let mut largest = 0.0_f64;
        for &(mode, frames) in changes {
            stage.set_mode(mode);
            for _ in 0..frames {
                let next = stage.process([0.5; 2])[0];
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
                let mut stage = FilterStage::new(SR, from, 1_000.0, 0.5, EndStops::NONE);
                stage.set_amounts(0.3, 1.0);
                for _ in 0..4_000 {
                    stage.process([0.5; 2]);
                }
                stage.set_mode(to);
                let mut last = 0.0;
                for _ in 0..8_000 {
                    last = stage.process([0.5; 2])[0];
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

    /// A tone at `hz` of `level`, at frame `n`.
    fn sine(hz: f64, level: f64, n: usize) -> f64 {
        (TAU * hz * n as f64 / SR).sin() * level
    }

    #[test]
    fn a_third_mode_asked_for_during_a_crossing_is_all_that_is_heard_a_fiftieth_of_a_second_on() {
        // Each of the three modes is a filter of its own.
        let (first, second, third) = (
            FilterMode::LowPass,
            FilterMode::AcidLowPass,
            FilterMode::LowPass6,
        );
        let input = |n| sine(220.0, 0.3, n);
        let rest = 4_000;
        // The largest step from one frame to the next of a stage resting in `from` and
        // then asked for each of `asked` in turn, at the frame beside it, and what it
        // gave.
        let run = |from, asked: &[(usize, FilterMode)]| {
            let mut stage = FilterStage::new(SR, from, 1_000.0, 0.5, EndStops::NONE);
            let heard: Vec<f64> = (0..rest + 6_000)
                .map(|n| {
                    for &(at, mode) in asked {
                        if n == at {
                            stage.set_mode(mode);
                        }
                    }
                    stage.process([input(n); 2])[0]
                })
                .collect();
            let step = heard[rest - 1..]
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0, f64::max);
            (step, heard)
        };
        // A crossing between any two of them, alone.
        let crossing = [first, second, third]
            .into_iter()
            .flat_map(|from| [first, second, third].map(move |to| (from, to)))
            .filter(|(from, to)| from != to)
            .map(|(from, to)| run(from, &[(rest, to)]).0)
            .fold(0.0, f64::max);

        // The third is asked for two milliseconds into the crossing to the second.
        let asked_again = rest + (0.002 * SR) as usize;
        let (step, heard) = run(first, &[(rest, second), (asked_again, third)]);
        assert!(
            step <= crossing,
            "a step of {step} where a crossing's is {crossing}"
        );
        // The second arrives a hundredth of a second after it was asked for, and the third
        // comes into the path from the next frame holding nothing: from a fiftieth of a
        // second after the second was asked for, what is heard is that filter alone.
        let enters = rest + (0.01 * SR) as usize;
        let mut alone = FilterStage::new(SR, third, 1_000.0, 0.5, EndStops::NONE);
        let alone: Vec<f64> = (enters..heard.len())
            .map(|n| alone.process([input(n); 2])[0])
            .collect();
        let on = rest + (0.02 * SR) as usize;
        for n in on..heard.len() {
            assert_eq!(heard[n], alone[n - enters], "frame {}", n - rest);
        }
        // Until then, something else was heard too.
        assert_ne!(heard[on - 2], alone[on - 2 - enters]);
    }

    /// The level a stage passes a tone at `hz` at, in decibels, at `sr`.
    fn passed_db(stage: &mut FilterStage, hz: f64, sr: f64) -> f64 {
        let (warmup, measure) = ((sr * 0.15) as usize, (sr * 0.1) as usize);
        let (mut inward, mut outward) = (0.0, 0.0);
        for n in 0..warmup + measure {
            // Quiet enough that the acid ladder's own saturation leaves it be.
            let x = (TAU * hz * n as f64 / sr).sin() * 0.02;
            let y = stage.process([x; 2])[0];
            if n >= warmup {
                inward += x * x;
                outward += y * y;
            }
        }
        lin_to_db((outward / inward).sqrt())
    }

    #[test]
    fn each_mode_of_a_stage_passes_a_tone_as_its_response_says() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for mode in FilterMode::ALL {
                let mut stage = FilterStage::new(sr, mode, 1_000.0, 0.65, EndStops::NONE);
                for hz in [250.0, 1_000.0, 3_500.0] {
                    let heard = passed_db(&mut stage, hz, sr);
                    let response = filter_magnitude_db(mode, 1_000.0, 0.65, hz, sr);
                    assert!(
                        (heard - response).abs() < 0.5,
                        "{mode:?} at {sr}: {heard:.2} dB at {hz} Hz where {response:.2} dB is"
                    );
                }
            }
        }
    }

    #[test]
    fn a_filter_is_tuned_no_lower_than_twenty_hertz() {
        // A 6 dB low-pass passes a tone at its cutoff three decibels down.
        for (base, octaves) in [(20.0, 0.0), (5.0, 0.0), (1_000.0, -40.0)] {
            let mut stage =
                FilterStage::new(SR, FilterMode::LowPass6, 1_000.0, 0.0, EndStops::NONE);
            stage.tune(
                Asked {
                    cutoff_hz: base,
                    resonance: 0.0,
                    moved: false,
                },
                |_| Tuning {
                    octaves,
                    resonance: 0.0,
                },
            );
            let heard = tone(&mut stage, 20.0, 28_800);
            let db = lin_to_db(passed(&heard, 4_800, 24_000));
            assert!(
                (db + 3.01).abs() < 0.1,
                "tuned to {base} Hz and {octaves} octaves: {db:.2} dB at 20 Hz"
            );
        }
    }

    #[test]
    fn a_cutoff_past_either_end_is_that_end_and_one_that_is_no_number_stays() {
        // What a stage in the 6 dB mode, tuned to each of `tunings` in turn, gives of a
        // tone.
        let heard = |tunings: &[(f64, f64)]| {
            let mut stage =
                FilterStage::new(SR, FilterMode::LowPass6, 1_000.0, 0.0, EndStops::NONE);
            for &(base, octaves) in tunings {
                stage.tune(
                    Asked {
                        cutoff_hz: base,
                        resonance: 0.0,
                        moved: false,
                    },
                    |_| Tuning {
                        octaves,
                        resonance: 0.0,
                    },
                );
            }
            tone(&mut stage, 3_000.0, 2_400)
        };
        let (top, bottom, at) = (
            heard(&[(1e12, 0.0)]),
            heard(&[(1e-12, 0.0)]),
            heard(&[(300.0, 0.0)]),
        );
        assert!(top != bottom && top != at && bottom != at);
        for past in [
            (1_000.0, 1_100.0),
            (1_000.0, 1e300),
            (1_000.0, f64::INFINITY),
            (f64::INFINITY, 0.0),
            (f64::MAX, 2.0),
        ] {
            assert!(heard(&[past]) == top, "{past:?} is the top");
        }
        for past in [
            (1_000.0, -1_100.0),
            (1_000.0, -1e300),
            (1_000.0, f64::NEG_INFINITY),
            (0.0, 0.0),
            (-5.0, 3.0),
            (f64::NEG_INFINITY, 0.0),
        ] {
            assert!(heard(&[past]) == bottom, "{past:?} is the bottom");
        }
        for nothing in [
            (f64::NAN, 0.0),
            (1_000.0, f64::NAN),
            (f64::INFINITY, f64::NEG_INFINITY),
            (0.0, f64::INFINITY),
        ] {
            assert!(heard(&[(300.0, 0.0), nothing]) == at, "{nothing:?} stays");
        }
    }

    /// The power of `sound` at `hz`, under a Hann window.
    fn power_at(sound: &[f64], hz: f64) -> f64 {
        let last = (sound.len() - 1) as f64;
        let (re, im) = sound
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (n, x)| {
                let window = 0.5 - 0.5 * (TAU * n as f64 / last).cos();
                let phase = TAU * hz * n as f64 / SR;
                (re + x * window * phase.cos(), im + x * window * phase.sin())
            });
        re * re + im * im
    }

    #[test]
    fn a_stage_driven_into_its_soft_clip_gives_odd_harmonics_and_one_not_driven_none() {
        let harmonics = |drive| {
            let mut stage =
                FilterStage::new(SR, FilterMode::LowPass, 18_000.0, 0.0, EndStops::NONE);
            stage.set_amounts(drive, 1.0);
            let out: Vec<f64> = (0..9_600)
                .map(|n| stage.process([sine(200.0, 0.5, n); 2])[0])
                .skip(4_800)
                .collect();
            (power_at(&out, 200.0), power_at(&out, 600.0))
        };
        let (first, third) = harmonics(0.0);
        assert!(third < first * 1e-9, "{third} of {first} with no drive");
        let (first, third) = harmonics(1.0);
        assert!(third > first * 1e-3, "{third} of {first} driven");
    }

    /// A frame of each kind a stage can be handed, by `n`: a sound, a level far past
    /// what is heard, values too small to hold, a negative zero, and values that are not
    /// numbers or have no end.
    fn every_kind(sr: f64, n: usize) -> [f64; 2] {
        let t = n as f64 / sr;
        let x = (TAU * 330.0 * t).sin() * 0.8 + (TAU * 4_100.0 * t).sin() * 0.3;
        match n % 97 {
            11 => [f64::NAN, x],
            23 => [x, f64::INFINITY],
            37 => [f64::NEG_INFINITY, -0.0],
            53 => [1e-310, -1e-310],
            71 => [40.0, -40.0],
            _ => [x, -0.7 * x],
        }
    }

    #[test]
    fn a_stage_at_rest_gives_bit_for_bit_what_a_frame_worked_out_in_full_gives() {
        let modes = FilterMode::ALL;
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for (m, mode) in modes.into_iter().enumerate() {
                let next_mode = modes[(m + 1) % modes.len()];
                // In the path, and at either end of the cutoff's range with no resonance,
                // where a low-pass or a high-pass leaves it.
                for (cutoff_hz, resonance) in [(900.0, 0.6), (20_000.0, 0.0), (20.0, 0.0)] {
                    for (drive, mix) in [(0.0, 1.0), (0.7, 1.0), (0.0, 0.4), (0.7, 0.4)] {
                        let mut stage = FilterStage::new(sr, mode, cutoff_hz, resonance, ends());
                        stage.set_amounts(drive, mix);
                        let mut in_full = stage;
                        for n in 0..3_000 {
                            let both = [&mut stage, &mut in_full];
                            for each in both {
                                match n {
                                    700 => each.set_mode(next_mode),
                                    1_400 => {
                                        each.tune(
                                            Asked {
                                                cutoff_hz: 2_000.0,
                                                resonance: 0.3,
                                                moved: false,
                                            },
                                            |_| Tuning {
                                                octaves: 0.0,
                                                resonance: 0.3,
                                            },
                                        );
                                        each.set_amounts(0.7 - drive, 1.0);
                                    }
                                    2_100 => each.tune(
                                        Asked {
                                            cutoff_hz,
                                            resonance: 0.0,
                                            moved: false,
                                        },
                                        |_| Tuning {
                                            octaves: 0.0,
                                            resonance: 0.0,
                                        },
                                    ),
                                    2_600 => {
                                        each.set_mode(mode);
                                        each.reset();
                                    }
                                    _ => {}
                                }
                            }
                            let input = every_kind(sr, n);
                            let heard = stage.process(input).map(f64::to_bits);
                            let worked = in_full.moving(input).map(f64::to_bits);
                            assert_eq!(
                                heard, worked,
                                "{mode:?} at {cutoff_hz} Hz, {sr} Hz, drive {drive}, mix {mix}, frame {n}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn with_no_mix_what_comes_in_goes_out_as_it_came() {
        let mut stage = FilterStage::new(SR, FilterMode::AcidLowPass, 300.0, 0.9, EndStops::NONE);
        stage.set_amounts(1.0, 0.0);
        for n in 0..4_000 {
            if n == 1_000 {
                stage.set_mode(FilterMode::HighPass);
            }
            let x = (TAU * 220.0 * n as f64 / SR).sin() * 1.7;
            let input = [x, -0.5 * x];
            assert_eq!(stage.process(input), input, "frame {n}");
        }
    }

    /// Runs a tone at `hz` through `stage` for `frames`, returning what came in and what
    /// went out.
    fn tone(stage: &mut FilterStage, hz: f64, frames: usize) -> Vec<(f64, f64)> {
        (0..frames)
            .map(|n| {
                let x = sine(hz, 0.05, n);
                (x, stage.process([x; 2])[0])
            })
            .collect()
    }

    #[test]
    fn every_filter_in_the_path_or_waiting_for_it_is_tuned_where_the_stage_is() {
        let mut stage = FilterStage::new(SR, FilterMode::AcidLowPass, 200.0, 0.0, EndStops::NONE);
        tone(&mut stage, 1_000.0, 4_000);
        stage.set_mode(FilterMode::LowPass6);
        tone(&mut stage, 1_000.0, 24);
        // Retuned while it crosses, both are opened: a tone well below the cutoff
        // passes whole through the crossing.
        stage.tune(
            Asked {
                cutoff_hz: 8_000.0,
                resonance: 0.0,
                moved: false,
            },
            |_| Tuning {
                octaves: 0.0,
                resonance: 0.0,
            },
        );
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
        let mut stage = FilterStage::new(SR, mode, 150.0, 0.95, EndStops::NONE);
        for n in 0..2_000 {
            let x = if n % 400 < 200 { 0.5 } else { -0.5 };
            stage.process([x; 2]);
        }
        stage
    }

    #[test]
    fn a_filter_that_comes_back_into_the_path_holds_nothing_it_held_when_it_left() {
        for (first, other) in [
            (FilterMode::LowPass, FilterMode::AcidLowPass),
            (FilterMode::AcidLowPass, FilterMode::LowPass),
            (FilterMode::LowPass6, FilterMode::BandPass),
            (FilterMode::HighPass, FilterMode::LowPass6),
        ] {
            // It leaves the path ringing, crossed over to another in silence.
            let mut stage = ringing(first);
            stage.set_mode(other);
            let rang = (0..2_000)
                .map(|_| stage.process([0.0; 2])[0].abs())
                .fold(0.0, f64::max);
            assert!(rang > 0.01, "{first:?} rang as it left: {rang}");
            // Back in the path, it gives silence for silence.
            stage.set_mode(first);
            for n in 0..4_000 {
                let heard = stage.process([0.0; 2]);
                assert_eq!(heard, [0.0; 2], "{first:?} back from {other:?}: frame {n}");
            }
        }
    }

    #[test]
    fn a_settled_stage_goes_on_in_a_filter_that_stays_and_is_silent_in_one_that_comes_in() {
        // From one mode of the state-variable filter to another, the filter stays in the
        // path, and its ring goes on as one that was always in the mode settled in.
        let mut settled = ringing(FilterMode::LowPass);
        let mut always = ringing(FilterMode::BandPass);
        settled.set_mode(FilterMode::BandPass);
        settled.settle();
        let mut kept = 0.0_f64;
        for n in 0..2_000 {
            let heard = settled.process([0.0; 2]);
            assert_eq!(heard, always.process([0.0; 2]), "frame {n}");
            kept = kept.max(heard[0].abs());
        }
        assert!(kept > 0.01, "the ring went on: {kept}");

        // From the acid ladder to the state-variable filter, the ladder's ring is heard no
        // more, and the filter that comes in holds nothing.
        let mut left = ringing(FilterMode::AcidLowPass);
        left.set_mode(FilterMode::LowPass);
        left.settle();
        for n in 0..2_000 {
            assert_eq!(left.process([0.0; 2]), [0.0; 2], "frame {n}");
        }

        // A cleared one holds nothing and stays in its mode.
        let mut cleared = ringing(FilterMode::AcidLowPass);
        cleared.clear();
        assert_eq!(cleared.mode(), FilterMode::AcidLowPass);
        for n in 0..2_000 {
            assert_eq!(cleared.process([0.0; 2]), [0.0; 2], "frame {n}");
        }

        // Settling mid-end-stop crossfade snaps out of the path at once so the very next
        // frame passes dry untouched.
        let mut opening = FilterStage::new(SR, FilterMode::LowPass, 10_000.0, 0.0, ends());
        opening.tune(
            Asked {
                cutoff_hz: 20_000.0,
                resonance: 0.0,
                moved: false,
            },
            |_| Tuning {
                octaves: 0.0,
                resonance: 0.0,
            },
        );
        assert!(!opening.is_out_of_path());
        opening.settle();
        assert!(opening.is_out_of_path());
        assert_eq!(opening.process([0.75, -0.5]), [0.75, -0.5]);
    }

    #[test]
    fn a_crossing_moves_on_through_silence_as_if_it_had_been_played() {
        let mut played = FilterStage::new(SR, FilterMode::LowPass, 1_000.0, 0.3, EndStops::NONE);
        let mut slept = played;
        for stage in [&mut played, &mut slept] {
            stage.set_mode(FilterMode::AcidLowPass);
        }
        for _ in 0..60 {
            played.process([0.0; 2]);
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

        // An end-stop crossfade also advances through silence identically to processing
        // zero frames.
        let mut played_end = FilterStage::new(SR, FilterMode::LowPass, 10_000.0, 0.0, ends());
        let mut slept_end = played_end;
        let top = Asked {
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            moved: false,
        };
        for stage in [&mut played_end, &mut slept_end] {
            stage.tune(top, |_| Tuning {
                octaves: 0.0,
                resonance: 0.0,
            });
        }
        for _ in 0..100 {
            played_end.process([0.0; 2]);
        }
        slept_end.advance_silent(100);
        let woken_hi = |stage: &mut FilterStage| tone(stage, 15_000.0, 400);
        for (n, (a, b)) in woken_hi(&mut played_end)
            .iter()
            .zip(woken_hi(&mut slept_end))
            .enumerate()
        {
            assert!(
                (a.1 - b.1).abs() < 1e-12,
                "end-stop frame {n}: {} against {}",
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
            stage.process([0.0; 2]);
        }
        assert!(stage.quiet());
    }
}
