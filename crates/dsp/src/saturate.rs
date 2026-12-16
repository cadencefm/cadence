//! Continuous zero-pop saturation waveshapers, and the drive stage built on them
//! (`Tape` / `HardClip` / `Fold`, with zero-alloc 2× oversampling across all three
//! modes): [`DriveStage`] is the one signal path, which the mixer's [`Drive`] and a
//! voice's drive module each run.
//!
//! All waveshapers satisfy exact identity `f(x, 0.0) == x` with smooth continuity
//! across `drive ∈ [0.0, 1.0]` for click-free drive automation from zero.

use crate::biquad::DcBlocker;
use crate::bounds;
use crate::fade::{crossed, BypassFader, BypassStep, Crossing, Crossover, Weight};
use crate::finite::{
    flush_denormal, sanitize_at_least, sanitize_clamp, sanitize_frame, sanitize_sample,
    sanitize_unit,
};
use crate::gain::mix_stereo;
use crate::high_cut::HighCut;
use crate::level::db_to_lin;
use crate::rate::sanitize_sample_rate;
use crate::smooth::{Pace, Smoother, GLIDE_MS};

modes! {
    /// The waveshaper circuit a drive stage models.
    #[derive(Default)]
    pub enum DriveMode {
        #[default]
        Tape,
        HardClip,
        Fold,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrivePatch {
    pub mode: DriveMode,
    pub drive: f32,
    pub asymmetry: f32,
    pub tone_hz: f32,
    pub output_db: f32,
    pub mix: f32,
    /// Whether the offset a shape leaves is taken out. A shape that treats the two
    /// halves of a wave differently leaves one, and it stays unless this is set.
    pub block_dc: bool,
}

impl DrivePatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        mode: DriveMode::Tape,
        drive: 0.35,
        asymmetry: 0.0,
        tone_hz: 7500.0,
        output_db: 0.0,
        mix: 1.0,
        block_dc: false,
    };
}

impl Default for DrivePatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Minimum post-shaper tone low-pass cutoff in Hz shared by `Drive` and `DriveModule`.
pub const DRIVE_MIN_TONE_HZ: f32 = 600.0;
/// Maximum post-shaper tone low-pass cutoff in Hz shared by `Drive` and `DriveModule`.
pub const DRIVE_MAX_TONE_HZ: f32 = 18_000.0;
/// Minimum post-shaper output trim in dB shared by `Drive` and `DriveModule`.
pub const DRIVE_MIN_OUTPUT_DB: f32 = -12.0;
/// Maximum post-shaper output trim in dB shared by `Drive` and `DriveModule`.
pub const DRIVE_MAX_OUTPUT_DB: f32 = 6.0;

/// How little a `tanh` stage is driven, as the gain `k` it multiplies a sample by before
/// its `tanh`, below which it is taken for the straight line it then nearly is, and a
/// sample through it costs a multiplication instead of a `tanh`.
///
/// Below it, `tanh(k x) / tanh(k)` parts from `x` by about `k² (x² - 1) / 3` of the
/// sample: less than a step of an `f32` sample within full scale, and less than a
/// millionth of the sample up to `+24 dBFS`, which is as much as about fourteen steps of
/// an `f32` sample there. It is the largest power of ten at which the line stays within
/// a millionth of the curve that far up.
const STRAIGHT_LINE_GAIN: f64 = 1e-4;

/// A symmetric soft clip for a voice or a filter's drive, worked out once for where
/// its `drive` is, from `0.0` to `1.0`, and then applied to each sample. With no drive it
/// passes a sample as it is; it shapes the two halves of a wave alike, and what it gives
/// is bounded.
#[derive(Clone, Copy, Debug)]
pub struct SoftClipCoeffs {
    k: f64,
    scale: f64,
    bypass: bool,
    linear_only: bool,
}

impl SoftClipCoeffs {
    pub const BYPASS: Self = Self {
        k: 0.0,
        scale: 1.0,
        bypass: true,
        linear_only: false,
    };

    #[inline]
    pub fn new(drive: f64) -> Self {
        let d = sanitize_unit(drive);
        if d <= 0.0 {
            return Self::BYPASS;
        }
        let k = d * 5.0;
        let comp = (1.0 + k).powf(-0.22);
        if k < STRAIGHT_LINE_GAIN {
            return Self {
                k,
                scale: comp,
                bypass: false,
                linear_only: true,
            };
        }
        Self {
            k,
            scale: comp / k.tanh(),
            bypass: false,
            linear_only: false,
        }
    }

    #[inline]
    pub fn shape(self, x: f64) -> f64 {
        let x = sanitize_sample(x);
        if self.bypass {
            return x;
        }
        if self.linear_only {
            return x * self.scale;
        }
        (self.k * x).tanh() * self.scale
    }
}

/// How hard a drive is driven and how lopsided its shape is, each held to its range
/// ([`bounds::DRIVE`], [`bounds::ASYMMETRY`]) as this is made: what is past an end is
/// that end, and what is not a number is none.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Amounts {
    drive: f64,
    asymmetry: f64,
}

impl Amounts {
    const NONE: Self = Self {
        drive: 0.0,
        asymmetry: 0.0,
    };

    #[inline]
    fn new(drive: f64, asymmetry: f64) -> Self {
        Self {
            drive: Self::held(drive, bounds::DRIVE),
            asymmetry: Self::held(asymmetry, bounds::ASYMMETRY),
        }
    }

    /// `amount` held to `range`.
    #[inline]
    fn held(amount: f64, range: std::ops::RangeInclusive<f32>) -> f64 {
        let (low, high) = range.into_inner();
        sanitize_clamp(amount, f64::from(low), f64::from(high), 0.0)
    }
}

/// A circuit's shape, kept with what it was worked out from.
#[derive(Clone, Copy, Debug)]
struct Shaped {
    of: (Amounts, DriveMode),
    shape: DriveShaperCoeffs,
}

impl Shaped {
    /// The shape of `mode` with no drive, which passes what it is given.
    const fn at_rest(mode: DriveMode) -> Self {
        Self {
            of: (Amounts::NONE, mode),
            shape: DriveShaperCoeffs::BYPASS,
        }
    }

    /// The shape of `mode` at `amounts`, worked out again only when either has moved.
    #[inline]
    fn at(&mut self, amounts: Amounts, mode: DriveMode) -> DriveShaperCoeffs {
        if (amounts, mode) != self.of {
            self.of = (amounts, mode);
            self.shape = DriveShaperCoeffs::new(amounts, mode);
        }
        self.shape
    }
}

/// The shape a drive gives a sample, worked out once for where its [`Amounts`] are and
/// then applied to each sample.
///
/// - [`DriveMode::Tape`]: tube and tape saturation (`0 -> 14×` overdrive); `asymmetry`
///   shifts the bias, for 2nd and 4th harmonics.
/// - [`DriveMode::HardClip`]: an op-amp and diode clipper (`1× -> 64.5×`, `+36 dB` of
///   overdrive) with a knee at `0.96` and `k^(-0.15)` output compensation;
///   `asymmetry` curves the signal before the clip and sets the two rails apart.
/// - [`DriveMode::Fold`]: a sine wavefolder (`k = 1 + 2.5 d + 14 d^2`); `asymmetry`
///   offsets where it folds, for even harmonics.
///
/// With no drive every circuit passes a sample as it is, each gives `0.0` for `0.0`,
/// and with no asymmetry each shapes the two halves of a wave alike.
#[derive(Clone, Copy, Debug)]
struct DriveShaperCoeffs {
    mode: DriveMode,
    bypass: bool,
    linear_only: bool,
    has_asym: bool,
    k: f64,
    bias: f64,
    bias_offset: f64,
    scale: f64,
    w: f64,
    quad: f64,
    ceil_pos: f64,
    ceil_neg: f64,
}

impl DriveShaperCoeffs {
    const BYPASS: Self = Self {
        mode: DriveMode::Tape,
        bypass: true,
        linear_only: false,
        has_asym: false,
        k: 0.0,
        bias: 0.0,
        bias_offset: 0.0,
        scale: 1.0,
        w: 0.0,
        quad: 0.0,
        ceil_pos: 1.0,
        ceil_neg: 1.0,
    };

    #[inline]
    fn new(amounts: Amounts, mode: DriveMode) -> Self {
        let Amounts {
            drive: d,
            asymmetry: a,
        } = amounts;
        if d <= 0.0 {
            return Self::BYPASS;
        }
        let d2 = d * d;
        let has_asym = a != 0.0;
        let env_a = if has_asym {
            1.0 - (-5.0 * d).exp()
        } else {
            0.0
        };
        match mode {
            DriveMode::Tape => {
                let k = d * 1.5 + d2 * 12.5;
                let bias = 0.70 * a * env_a;
                let comp = (1.0 + k).powf(-0.18);
                if k < STRAIGHT_LINE_GAIN {
                    Self {
                        mode,
                        bypass: false,
                        linear_only: true,
                        has_asym,
                        k,
                        bias,
                        bias_offset: 0.0,
                        scale: comp,
                        w: 0.0,
                        quad: 0.0,
                        ceil_pos: 1.0,
                        ceil_neg: 1.0,
                    }
                } else {
                    Self {
                        mode,
                        bypass: false,
                        linear_only: false,
                        has_asym,
                        k,
                        bias,
                        bias_offset: bias.tanh(),
                        scale: comp / k.tanh(),
                        w: 0.0,
                        quad: 0.0,
                        ceil_pos: 1.0,
                        ceil_neg: 1.0,
                    }
                }
            }
            DriveMode::HardClip => {
                let k = 1.0 + d * 2.5 + d2 * 16.0 + d2 * d * 45.0;
                let w = 1.0 - (-30.0 * d2).exp();
                let comp = k.powf(-0.15);
                Self {
                    mode,
                    bypass: false,
                    linear_only: false,
                    has_asym,
                    k,
                    bias: 0.0,
                    bias_offset: 0.0,
                    scale: comp * w,
                    w,
                    quad: 0.24 * a * env_a,
                    ceil_pos: 1.0 - 0.30 * a * env_a,
                    ceil_neg: 1.0 + 0.30 * a * env_a,
                }
            }
            DriveMode::Fold => {
                let k = 1.0 + d * 2.5 + d2 * 14.0;
                let w = 1.0 - (-30.0 * d2).exp();
                let env_5d = if has_asym {
                    env_a
                } else {
                    1.0 - (-5.0 * d).exp()
                };
                let fold_scale = 1.0 / (1.0 + 0.5 * env_5d);
                let bias = 0.55 * a * env_a;
                Self {
                    mode,
                    bypass: false,
                    linear_only: false,
                    has_asym,
                    k,
                    bias,
                    bias_offset: bias.sin(),
                    scale: fold_scale * w,
                    w,
                    quad: 0.0,
                    ceil_pos: 1.0,
                    ceil_neg: 1.0,
                }
            }
        }
    }

    #[inline]
    const fn is_bypass(self) -> bool {
        self.bypass
    }

    #[inline]
    fn shape(self, x: f64) -> f64 {
        let x = sanitize_sample(x);
        if self.bypass {
            return x;
        }
        match self.mode {
            DriveMode::Tape => {
                if self.linear_only {
                    return x * self.scale;
                }
                ((self.k * x + self.bias).tanh() - self.bias_offset) * self.scale
            }
            DriveMode::HardClip => {
                let u = self.k * x;
                let u_asym = if !self.has_asym {
                    u
                } else {
                    u + self.quad * (u * u) / (1.0 + 0.5 * u.abs())
                };
                let ceil = if !self.has_asym {
                    1.0
                } else if u_asym >= 0.0 {
                    self.ceil_pos
                } else {
                    self.ceil_neg
                };
                let knee = 0.96 * ceil;
                let span = (ceil - knee).max(1e-6);
                let clipped = soft_knee(u_asym, knee, span);
                x * (1.0 - self.w) + clipped * self.scale
            }
            DriveMode::Fold => {
                let folded = (self.k * x + self.bias).sin() - self.bias_offset;
                x * (1.0 - self.w) + folded * self.scale
            }
        }
    }
}

/// The knee of the hard clip's rail.
///
/// Passes inputs with `|x| <= knee` bit-identically untouched, then compresses
/// overshoot smoothly via `tanh` into `(-knee - headroom, knee + headroom)`
/// with unit slope at `|x| == knee`. Non-finite inputs return `0.0`.
#[inline]
fn soft_knee(x: f64, knee: f64, headroom: f64) -> f64 {
    let x = sanitize_sample(x);
    let knee = sanitize_at_least(knee, 0.0);
    let a = x.abs();
    if a <= knee {
        return x;
    }
    if !headroom.is_finite() || headroom <= 0.0 {
        return x.signum() * knee;
    }
    x.signum() * (knee + headroom * ((a - knee) / headroom).tanh())
}

/// 9th-order elliptic polyphase allpass halfband 2× oversampler coefficients (`65 dB` stopband).
///
/// Transfer function `H(z) = 0.5 · (A0(z²) + z⁻¹ · A1(z²))`, where each branch cascades two
/// first-order allpass sections `(a + z⁻²) / (1 + a·z⁻²)`.
/// Passband ripple is `< 0.005 dB` up to `0.43·fs` (`19 kHz` at `44.1 kHz`) with `>= 65 dB`
/// image/alias suppression above `0.59·fs`.
const HALFBAND_A0: [f64; 2] = [0.089_432_841_682, 0.576_520_547_749];
const HALFBAND_A1: [f64; 2] = [0.310_201_463_863, 0.850_257_852_675];

/// Zero-allocation stereo polyphase allpass halfband 2× upsampler + downsampler.
///
/// Uses Direct-Form II Transposed first-order allpass stages (1 `f64` state per stage per
/// channel, 144 bytes total for stereo up+down) so passband frequencies up to `19 kHz`
/// pass with `< 0.01 dB` ripple while nonlinear foldback aliases are suppressed by `> 40 dB`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Halfband2x {
    up_a0: [[f64; 2]; 2],
    up_a1: [[f64; 2]; 2],
    dn_a0: [[f64; 2]; 2],
    dn_a1: [[f64; 2]; 2],
    dn_odd_prev: [f64; 2],
}

impl Halfband2x {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    #[inline]
    fn cascade(state: &mut [f64; 2], coeffs: &[f64; 2], mut x: f64) -> f64 {
        for (s, &a) in state.iter_mut().zip(coeffs) {
            let y = a * x + *s;
            *s = flush_denormal(x - a * y);
            x = y;
        }
        x
    }

    /// Upsample one mono base-rate sample (channel 0) into `(even, odd)` double-rate samples.
    #[inline]
    pub fn upsample_mono(&mut self, input: f64) -> (f64, f64) {
        let x0 = sanitize_sample(input);
        let even = Self::cascade(&mut self.up_a0[0], &HALFBAND_A0, x0);
        let odd = Self::cascade(&mut self.up_a1[0], &HALFBAND_A1, x0);
        (even, odd)
    }

    /// Upsample one stereo base-rate frame into `(even, odd)` double-rate frames.
    #[inline]
    fn upsample_stereo(&mut self, input: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let x0 = sanitize_sample(input[0]);
        let x1 = sanitize_sample(input[1]);
        let even = [
            Self::cascade(&mut self.up_a0[0], &HALFBAND_A0, x0),
            Self::cascade(&mut self.up_a0[1], &HALFBAND_A0, x1),
        ];
        let odd = [
            Self::cascade(&mut self.up_a1[0], &HALFBAND_A1, x0),
            Self::cascade(&mut self.up_a1[1], &HALFBAND_A1, x1),
        ];
        (even, odd)
    }

    /// Downsample one `(even, odd)` double-rate frame pair back into one stereo base-rate frame.
    #[inline]
    pub fn downsample_stereo(&mut self, even: [f64; 2], odd: [f64; 2]) -> [f64; 2] {
        let e0 = sanitize_sample(even[0]);
        let e1 = sanitize_sample(even[1]);
        let o0 = sanitize_sample(odd[0]);
        let o1 = sanitize_sample(odd[1]);
        let out = [
            0.5 * (Self::cascade(&mut self.dn_a0[0], &HALFBAND_A0, e0)
                + Self::cascade(&mut self.dn_a1[0], &HALFBAND_A1, self.dn_odd_prev[0])),
            0.5 * (Self::cascade(&mut self.dn_a0[1], &HALFBAND_A0, e1)
                + Self::cascade(&mut self.dn_a1[1], &HALFBAND_A1, self.dn_odd_prev[1])),
        ];
        self.dn_odd_prev = [o0, o1];
        out
    }

    /// Process one stereo frame at 2× oversampling through a double-rate stereo closure `f`.
    #[inline]
    fn process_stereo_with(
        &mut self,
        input: [f64; 2],
        mut f: impl FnMut([f64; 2]) -> [f64; 2],
    ) -> [f64; 2] {
        let (u_even, u_odd) = self.upsample_stereo(input);
        let y_even = f(u_even);
        let y_odd = f(u_odd);
        self.downsample_stereo(y_even, y_odd)
    }

    /// True once all internal filter states have decayed below the silence floor.
    #[inline]
    pub fn quiet(&self) -> bool {
        const EPS: f64 = 1e-10;
        self.up_a0
            .iter()
            .chain(self.up_a1.iter())
            .chain(self.dn_a0.iter())
            .chain(self.dn_a1.iter())
            .flatten()
            .chain(self.dn_odd_prev.iter())
            .all(|v| v.abs() < EPS)
    }
}

/// Zero-allocation stereo phase-alignment allpass matching the passband phase of
/// [`Halfband2x`] (`A0(z)²`) with exact unity magnitude (`0.000 dB`) at every frequency.
///
/// Running the dry sound through one keeps it in phase with the 2× oversampled shaped
/// sound it is mixed with in a [`DriveStage`], so the two do not comb.
#[derive(Clone, Copy, Debug, Default)]
struct Halfband2xDryAlign {
    stage1: [[f64; 2]; 2],
    stage2: [[f64; 2]; 2],
}

impl Halfband2xDryAlign {
    fn new() -> Self {
        Self::default()
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    /// Process one stereo frame through two cascaded `HALFBAND_A0` allpass stages (`A0(z)²`).
    #[inline]
    fn process_stereo(&mut self, input: [f64; 2]) -> [f64; 2] {
        let x0 = sanitize_sample(input[0]);
        let x1 = sanitize_sample(input[1]);
        let mid0 = Halfband2x::cascade(&mut self.stage1[0], &HALFBAND_A0, x0);
        let mid1 = Halfband2x::cascade(&mut self.stage1[1], &HALFBAND_A0, x1);
        [
            Halfband2x::cascade(&mut self.stage2[0], &HALFBAND_A0, mid0),
            Halfband2x::cascade(&mut self.stage2[1], &HALFBAND_A0, mid1),
        ]
    }

    /// True once all internal allpass states have decayed below the silence floor.
    #[inline]
    fn quiet(&self) -> bool {
        const EPS: f64 = 1e-10;
        self.stage1
            .iter()
            .chain(self.stage2.iter())
            .flatten()
            .all(|v| v.abs() < EPS)
    }
}

/// A stereo frame shaped at twice the rate.
#[inline]
fn shape_drive_oversampled_2x_coeffs(
    os: &mut Halfband2x,
    input: [f64; 2],
    coeffs: DriveShaperCoeffs,
) -> [f64; 2] {
    if coeffs.is_bypass() {
        return os.process_stereo_with(input, |x| x);
    }
    os.process_stereo_with(input, |x| [coeffs.shape(x[0]), coeffs.shape(x[1])])
}
/// The path a drive puts one stereo sound through: shaped at twice the rate by its
/// circuit, the offset the shape leaves taken out where that is asked for, its top cut
/// by its tone, set to its output level, and mixed with the sound that came in, held
/// back by as long as the shaping takes.
///
/// The mixer's [`Drive`] and a voice's drive module each run one, and hand it the
/// amounts that move from frame to frame. What is set on it the stage reaches itself:
/// a change of circuit crosses over, the tone is a [`HighCut`], and the DC blocker
/// fades in and out.
///
/// Nothing is in the path that a setting does not ask for but the oversampler, which
/// is there as long as the stage is. With no drive, the tone at the top of its range and
/// no DC block,
/// what comes in goes out late by the oversampler and at the level it came in, from a
/// steady level up to the top of what is heard; above that, toward half the rate, the
/// oversampler's filter takes it away. Nothing is allocated.
#[derive(Clone, Copy, Debug)]
pub struct DriveStage {
    circuit: Crossover<DriveMode>,
    os: Halfband2x,
    dry_align: Halfband2xDryAlign,
    dc_blocker: DcBlocker,
    /// How far the DC blocker is in the path. The blocker holds nothing while it is
    /// out of it.
    dc_block: Weight,
    tone: HighCut,
    /// The shape of the circuit in the path, and of the one it is crossing over to.
    shapes: [Shaped; 2],
    /// The output level, in decibels, that the gain below was worked out from.
    gain_of: f64,
    gain: f64,
}

impl DriveStage {
    /// A stage at `sample_rate`, where it is set and holding no sound.
    pub fn new(sample_rate: f64, mode: DriveMode, tone_hz: f32, block_dc: bool) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        Self {
            circuit: Crossover::new(mode, sample_rate),
            os: Halfband2x::new(),
            dry_align: Halfband2xDryAlign::new(),
            dc_blocker: DcBlocker::new(sample_rate),
            dc_block: Weight::new(Self::weight(block_dc), GLIDE_MS, sample_rate),
            tone: HighCut::new(sample_rate, bounds::TONE_HZ, tone_hz),
            shapes: [Shaped::at_rest(mode); 2],
            gain_of: 0.0,
            gain: 1.0,
        }
    }

    #[inline]
    fn weight(block_dc: bool) -> f64 {
        if block_dc {
            1.0
        } else {
            0.0
        }
    }

    /// The tone's cutoff as it is now, in hertz.
    #[inline]
    pub fn tone_hz(&self) -> f64 {
        self.tone.hz()
    }

    /// Sets what it moves to: another circuit is crossed over to, the tone glides, and
    /// the DC blocker fades in or out.
    #[inline]
    pub fn set(&mut self, mode: DriveMode, tone_hz: f32, block_dc: bool) {
        self.set_paced(mode, tone_hz, block_dc, Pace::Glide);
    }

    /// Switches the saturation circuit along its crossfade without disturbing the tone
    /// filter or DC blocker.
    #[inline]
    pub fn set_mode(&mut self, mode: DriveMode) {
        self.circuit.set(mode);
    }

    /// Aims the tone filter cutoff at `pace` without disturbing the circuit or DC blocker.
    #[inline]
    pub fn aim_tone(&mut self, tone_hz: f32, pace: Pace) {
        self.tone.aim(tone_hz, pace);
    }

    /// Fades the DC blocker in or out without disturbing the circuit or tone filter.
    #[inline]
    pub fn set_block_dc(&mut self, block_dc: bool) {
        self.dc_block.set_target(Self::weight(block_dc));
    }

    /// Sets what it moves to at `pace`: another circuit is crossed over to, the tone moves
    /// at `pace`, and the DC blocker fades in or out.
    #[inline]
    pub fn set_paced(&mut self, mode: DriveMode, tone_hz: f32, block_dc: bool, pace: Pace) {
        self.set_mode(mode);
        self.aim_tone(tone_hz, pace);
        self.set_block_dc(block_dc);
    }

    /// Is at once where it was going, and keeps the sound it holds.
    #[inline]
    pub fn settle(&mut self) {
        self.circuit.settle();
        self.tone.settle();
        self.dc_block.settle();
        self.rest_blocker(true);
    }

    /// Forgets the sound it holds, and stays where it is set.
    #[inline]
    pub fn clear(&mut self) {
        self.os.reset();
        self.dry_align.reset();
        self.tone.clear();
        self.dc_blocker.reset();
    }

    /// Is at once where it was going, and forgets the sound it holds.
    #[inline]
    pub fn reset(&mut self) {
        self.settle();
        self.clear();
        self.tone.reset();
    }

    /// Empties the blocker as it leaves the path, so that it comes back holding
    /// nothing, which is where it passes what it is first given.
    #[inline]
    fn rest_blocker(&mut self, was_in: bool) {
        if was_in && self.dc_block.current() <= 0.0 {
            self.dc_blocker.reset();
        }
    }

    /// The shaped sound without its offset, as far as the blocker is in the path.
    #[inline]
    fn level(&mut self, shaped: [f64; 2]) -> [f64; 2] {
        let was_in = self.dc_block.current() > 0.0;
        let weight = self.dc_block.step();
        if weight > 0.0 {
            let blocked = self.dc_blocker.process_stereo(shaped);
            return mix_stereo(shaped, blocked, weight);
        }
        self.rest_blocker(was_in);
        shaped
    }

    /// One frame through it, with the amounts it has for this frame: how hard it is
    /// driven from `0.0` to `1.0`, how lopsided the shape is from `-1.0` to `1.0`, the
    /// output level in decibels, and the share of the shaped sound in what goes out.
    /// Each is held to its range here.
    #[inline]
    pub fn process(
        &mut self,
        input: [f64; 2],
        drive: f64,
        asymmetry: f64,
        output_db: f64,
        mix: f64,
    ) -> [f64; 2] {
        let amounts = Amounts::new(drive, asymmetry);
        let dry = self.dry_align.process_stereo(input);
        let shaped = match self.circuit.step() {
            Crossing::Two { from, to, share } if amounts.drive > 0.0 => {
                // Both circuits run in the one oversampler, and are blended at its rate.
                let from = self.shapes[0].at(amounts, from);
                let to = self.shapes[1].at(amounts, to);
                self.os.process_stereo_with(input, |x| {
                    [
                        crossed(from.shape(x[0]), to.shape(x[0]), share),
                        crossed(from.shape(x[1]), to.shape(x[1]), share),
                    ]
                })
            }
            // One circuit, or two with no drive, where each passes what it is given.
            Crossing::One(mode) | Crossing::Two { to: mode, .. } => {
                let shape = self.shapes[0].at(amounts, mode);
                shape_drive_oversampled_2x_coeffs(&mut self.os, input, shape)
            }
        };
        let level = self.level(shaped);
        let toned = self.tone.process_stereo(level);
        let gain = self.gain(output_db);
        mix_stereo(dry, [toned[0] * gain, toned[1] * gain], mix)
    }

    /// The output level as a gain, worked out again only when the level has moved.
    #[inline]
    fn gain(&mut self, output_db: f64) -> f64 {
        let (low, high) = bounds::OUTPUT_DB.into_inner();
        let db = sanitize_clamp(output_db, f64::from(low), f64::from(high), 0.0);
        if db != self.gain_of {
            self.gain_of = db;
            self.gain = db_to_lin(db);
        }
        self.gain
    }

    /// Moves what it is reaching on by `frames` of silence, as that many calls to
    /// [`Self::process`] with nothing to hear would.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        if frames == 0 {
            return;
        }
        self.circuit.advance_silent(frames);
        let was_in = self.dc_block.current() > 0.0;
        self.dc_block.advance_silent(frames);
        self.rest_blocker(was_in);
        self.tone.advance_silent(frames);
    }

    /// Whether it holds nothing that would still be heard.
    #[inline]
    pub fn quiet(&self) -> bool {
        self.os.quiet() && self.dry_align.quiet() && self.tone.quiet() && self.dc_blocker.quiet()
    }
}

/// The mixer's drive: a [`DriveStage`] with its amounts gliding to where they are set,
/// and a bypass that fades. Nothing is allocated.
pub struct Drive {
    stage: DriveStage,
    drive: Smoother,
    asymmetry: Smoother,
    output_db: Smoother,
    mix: Smoother,
    bypass: BypassFader,
    last_patch: DrivePatch,
    last_pace: Pace,
    has_processed: bool,
}

impl Drive {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let default = DrivePatch::default();
        let mut d = Self {
            stage: DriveStage::new(sr, default.mode, default.tone_hz, default.block_dc),
            drive: Smoother::new(f64::from(default.drive), GLIDE_MS, sr),
            asymmetry: Smoother::new(f64::from(default.asymmetry), GLIDE_MS, sr),
            output_db: Smoother::new(f64::from(default.output_db), GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            last_patch: default,
            last_pace: Pace::Glide,
            has_processed: false,
        };
        d.set_parameters(default);
        d
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    #[cfg(test)]
    pub(crate) fn tone_hz_current(&self) -> f64 {
        self.stage.tone_hz()
    }

    pub fn reset(&mut self) {
        self.stage.reset();
        self.drive.snap(self.drive.target());
        self.asymmetry.snap(self.asymmetry.target());
        self.output_db.snap(self.output_db.target());
        self.mix.snap(self.mix.target());
        self.bypass.reset();
        self.last_pace = Pace::Glide;
        self.has_processed = false;
    }

    /// Snap all continuous parameters and transitions immediately to `patch` and mark the
    /// effect as initialized so a subsequent [`Self::set_parameters_paced`] ramps from
    /// `patch` rather than snapping again.
    pub fn snap_parameters(&mut self, patch: DrivePatch) {
        self.apply_parameters(patch, Pace::Glide, true);
    }

    pub fn set_parameters(&mut self, patch: DrivePatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Update parameters using `pace` for continuous smoothers; circuit switches and DC
    /// blocker transitions stay on their crossfade / glide.
    pub fn set_parameters_paced(&mut self, patch: DrivePatch, pace: Pace) {
        self.apply_parameters(patch, pace, false);
    }

    fn apply_parameters(&mut self, patch: DrivePatch, pace: Pace, force_snap: bool) {
        let def = DrivePatch::default();
        let within = |value: f32, range: std::ops::RangeInclusive<f32>, rest: f32| {
            let (low, high) = range.into_inner();
            sanitize_clamp(
                f64::from(value),
                f64::from(low),
                f64::from(high),
                f64::from(rest),
            )
        };
        let drive = within(patch.drive, bounds::DRIVE, def.drive);
        let asym = within(patch.asymmetry, bounds::ASYMMETRY, def.asymmetry);
        let out_db = within(patch.output_db, bounds::OUTPUT_DB, def.output_db);
        let mix = within(patch.mix, bounds::MIX, def.mix);
        let tone = within(patch.tone_hz, bounds::TONE_HZ, def.tone_hz) as f32;
        let sanitized = DrivePatch {
            mode: patch.mode,
            drive: drive as f32,
            asymmetry: asym as f32,
            tone_hz: tone,
            output_db: out_db as f32,
            mix: mix as f32,
            block_dc: patch.block_dc,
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
        if !force_snap && self.has_processed {
            self.stage.set_paced(patch.mode, tone, patch.block_dc, pace);
            self.drive.aim(drive, pace);
            self.asymmetry.aim(asym, pace);
            self.output_db.aim(out_db, pace);
            self.mix.aim(mix, pace);
        } else {
            self.stage
                .set_paced(patch.mode, tone, patch.block_dc, Pace::Glide);
            self.stage.settle();
            self.drive.snap(drive);
            self.asymmetry.snap(asym);
            self.output_db.snap(out_db);
            self.mix.snap(mix);
            if force_snap {
                self.has_processed = true;
            }
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        self.drive.advance_silent(frames);
        self.asymmetry.advance_silent(frames);
        self.output_db.advance_silent(frames);
        self.mix.advance_silent(frames);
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

        let dry64 = [f64::from(dry[0]), f64::from(dry[1])];
        let drive = self.drive.next();
        let asymmetry = self.asymmetry.next();
        let output_db = self.output_db.next();
        let mix = self.mix.next();
        let active = self.stage.process(dry64, drive, asymmetry, output_db, mix);
        let out = mix_stereo(dry64, active, bypass_w);
        [out[0] as f32, out[1] as f32]
    }
}

impl crate::effect::StereoEffect for Drive {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Drive::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
    }

    #[inline]
    fn reset(&mut self) {
        Drive::reset(self);
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.bypass.is_settled_for(bypassed) && (bypassed || self.stage.quiet())
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Drive::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gain into a `tanh` under which a drive is a straight line: a ten-thousandth.
    const LINE_UNDER: f64 = 1e-4;
    use std::f64::consts::TAU;

    fn soft_clip_drive(x: f32, drive: f32) -> f32 {
        SoftClipCoeffs::new(f64::from(drive)).shape(f64::from(x)) as f32
    }

    fn drive_shape_mode_asym_f64(x: f64, drive: f64, asymmetry: f64, mode: DriveMode) -> f64 {
        DriveShaperCoeffs::new(Amounts::new(drive, asymmetry), mode).shape(x)
    }

    fn drive_shape_mode_asym(x: f32, drive: f32, asymmetry: f32, mode: DriveMode) -> f32 {
        drive_shape_mode_asym_f64(f64::from(x), f64::from(drive), f64::from(asymmetry), mode) as f32
    }

    fn drive_shape_mode_f64(x: f64, drive: f64, mode: DriveMode) -> f64 {
        drive_shape_mode_asym_f64(x, drive, 0.0, mode)
    }

    fn drive_shape_mode(x: f32, drive: f32, mode: DriveMode) -> f32 {
        drive_shape_mode_f64(f64::from(x), f64::from(drive), mode) as f32
    }

    fn dft_mag(samples: &[f32], freq_hz: f64, sr: f64) -> f64 {
        let n = samples.len() as f64;
        let mut re = 0.0_f64;
        let mut im = 0.0_f64;
        for (i, &s) in samples.iter().enumerate() {
            let ph = TAU * freq_hz * i as f64 / sr;
            re += f64::from(s) * ph.cos();
            im -= f64::from(s) * ph.sin();
        }
        2.0 * re.hypot(im) / n
    }

    #[test]
    fn waveshapers_are_exact_identity_at_zero_and_continuous_near_zero_for_all_modes() {
        for &x in &[-1.0_f32, -0.75, -0.5, -0.1, 0.0, 0.1, 0.5, 0.75, 1.0] {
            assert_eq!(soft_clip_drive(x, 0.0), x);

            let sc_tiny = soft_clip_drive(x, 0.002);
            assert!(
                (sc_tiny - x).abs() < 0.01,
                "soft_clip_drive pop at drive=0.002 for x={x}: {sc_tiny} vs {x}"
            );

            for mode in DriveMode::ALL {
                assert_eq!(
                    drive_shape_mode(x, 0.0, mode),
                    x,
                    "{mode:?} must satisfy exact f(x, 0) == x"
                );
                let tiny = drive_shape_mode(x, 0.002, mode);
                assert!(
                    (tiny - x).abs() < 0.01,
                    "{mode:?} pop at drive=0.002 for x={x}: {tiny} vs {x}"
                );
            }
        }
        // Zero static DC offset at silence for any drive level across all modes.
        for i in 0..=20 {
            let d = i as f32 / 20.0;
            assert_eq!(soft_clip_drive(0.0, d), 0.0);
            for mode in DriveMode::ALL {
                assert!(
                    drive_shape_mode(0.0, d, mode).abs() < 1e-7,
                    "{mode:?} static DC at d={d}"
                );
            }
        }
        // With no asymmetry asked for, every circuit shapes the two halves of a wave
        // alike, so it leaves no offset and no even harmonic of its own.
        for mode in DriveMode::ALL {
            for &d in &[0.2, 0.5, 0.85, 1.0] {
                for &x in &[0.05, 0.25, 0.7, 1.0] {
                    let p = drive_shape_mode_f64(x, d, mode);
                    let n = drive_shape_mode_f64(-x, d, mode);
                    assert!(
                        (p + n).abs() < 1e-12,
                        "{mode:?} shapes the halves alike: d={d} x={x} p={p} n={n}"
                    );
                }
                let at_one = drive_shape_mode_f64(1.0, d, mode).abs();
                if mode == DriveMode::HardClip && d >= 0.5 {
                    assert!(
                        at_one <= 0.9,
                        "HardClip at x=1.0 d={d} must stay <= 0.9, got {at_one}"
                    );
                }
                assert!(
                    at_one <= 1.0,
                    "{mode:?} at x=1.0 d={d} must stay <= 1.0, got {at_one}"
                );
            }
        }
    }

    #[test]
    fn drive_processor_saturates_cleanly_with_minimal_dc_across_all_modes_and_sample_rates() {
        for mode in DriveMode::ALL {
            for sr in [44_100.0, 48_000.0, 96_000.0] {
                let mut drv = Drive::new(sr);
                drv.set_parameters(DrivePatch {
                    mode,
                    drive: 0.85,
                    asymmetry: 0.0,
                    tone_hz: 6000.0,
                    output_db: 0.0,
                    mix: 1.0,
                    block_dc: false,
                });
                drv.reset();
                let warmup = (sr * 0.25) as usize;
                let measure = (sr * 0.25) as usize;
                let mut dc_sum = 0.0_f64;
                let mut max_peak = 0.0_f32;
                for i in 0..(warmup + measure) {
                    let x = (TAU * 120.0 * i as f64 / sr).sin() as f32 * 0.8;
                    let y = drv.process([x, x], false);
                    assert!(y[0].is_finite() && y[1].is_finite());
                    max_peak = max_peak.max(y[0].abs());
                    if i >= warmup {
                        dc_sum += f64::from(y[0]);
                    }
                }
                let dc = (dc_sum / measure as f64).abs();
                assert!(max_peak < 1.2, "mode={mode:?} sr={sr}: max_peak={max_peak}");
                assert!(dc < 2e-3, "mode={mode:?} sr={sr}: dc={dc}");
            }
        }
    }

    #[test]
    fn hard_clip_pins_minus_20_dbfs_sine_into_strong_odd_harmonics() {
        let sr = 48_000.0;
        let f0 = 300.0; // integer cycles inside 4800-sample measurement window (30 exact cycles)
        for &drive in &[0.85_f32, 1.0_f32] {
            let mut drv = Drive::new(sr);
            drv.set_parameters(DrivePatch {
                mode: DriveMode::HardClip,
                drive,
                asymmetry: 0.0,
                tone_hz: 18_000.0,
                output_db: 0.0,
                mix: 1.0,
                block_dc: false,
            });
            drv.reset();
            let warmup = 4_800;
            let measure = 4_800;
            let mut buf = Vec::with_capacity(measure);
            for i in 0..(warmup + measure) {
                // -20 dBFS amplitude = 0.10
                let x = (TAU * f0 * i as f64 / sr).sin() as f32 * 0.10;
                let y = drv.process([x, x], false);
                if i >= warmup {
                    buf.push(y[0]);
                }
            }
            let h1 = dft_mag(&buf, f0, sr);
            let h2 = dft_mag(&buf, f0 * 2.0, sr);
            let h3 = dft_mag(&buf, f0 * 3.0, sr);
            let h5 = dft_mag(&buf, f0 * 5.0, sr);
            let h7 = dft_mag(&buf, f0 * 7.0, sr);
            assert!(
                h1 > 0.35,
                "drive={drive}: -20 dBFS input must pin strongly, h1={h1}"
            );
            assert!(
                h3 > h1 * 0.22 && h5 > h1 * 0.10 && h7 > h1 * 0.05,
                "drive={drive}: expected crisp odd harmonics 3f/5f/7f: h1={h1:.4} h3={h3:.4} h5={h5:.4} h7={h7:.4}"
            );
            assert!(
                h2 < h1 * 1e-3,
                "drive={drive}: odd-symmetric HardClip must have negligible 2nd harmonic: h2={h2:.6} h1={h1:.4}"
            );
        }
    }

    #[test]
    fn fold_mode_exhibits_non_monotonic_west_coast_foldback_and_2x_antialiasing() {
        // 1. Transfer curve must rise, peak, and fold back downward past zero as x sweeps 0..1.
        let samples: Vec<f64> = (0..=100)
            .map(|i| drive_shape_mode_f64(i as f64 / 100.0, 0.75, DriveMode::Fold))
            .collect();
        let max_val = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let min_val = samples.iter().copied().fold(f64::INFINITY, f64::min);
        let mut sign_reversals = 0usize;
        for w in samples.windows(3) {
            let d1 = w[1] - w[0];
            let d2 = w[2] - w[1];
            if d1 * d2 < 0.0 {
                sign_reversals += 1;
            }
        }
        assert!(
            max_val > 0.5 && min_val < -0.5 && sign_reversals >= 3,
            "Fold at d=0.75 must fold back non-monotonically across zero: max={max_val}, min={min_val}, reversals={sign_reversals}"
        );

        // 2. Verify Drive::process with 2x oversampling reduces foldback aliasing on high-freq tone
        // compared to naive 1x waveshaping at 48 kHz.
        let sr = 48_000.0;
        let freq = 4_000.0;
        let mut drv = Drive::new(sr);
        drv.set_parameters(DrivePatch {
            mode: DriveMode::Fold,
            drive: 0.7,
            asymmetry: 0.0,
            tone_hz: 18_000.0,
            output_db: 0.0,
            mix: 1.0,
            block_dc: false,
        });
        drv.reset();
        let warmup = 2_400;
        let measure = 4_800;
        let mut os_buf = Vec::with_capacity(measure);
        let mut naive_buf = Vec::with_capacity(measure);
        for i in 0..(warmup + measure) {
            let x = (TAU * freq * i as f64 / sr).sin() as f32 * 0.9;
            let y = drv.process([x, x], false);
            if i >= warmup {
                os_buf.push(y[0]);
                naive_buf.push(drive_shape_mode(x, 0.7, DriveMode::Fold));
            }
        }
        // Check a non-harmonic aliased frequency (e.g. 5*4k = 20k ok, 7*4k = 28k aliases to 20k,
        // 9*4k = 36k aliases to 12k, 11*4k = 44k aliases to 4k, 13*4k = 52k aliases to 4k).
        // Better: use an inharmonic prime-ish fundamental 3700 Hz so 9*3700=33300 aliases to 14700 Hz
        // and 11*3700=40700 aliases to 7300 Hz, distinct from harmonics!
        let f_in = 3_700.0;
        drv.reset();
        os_buf.clear();
        naive_buf.clear();
        for i in 0..(warmup + measure) {
            let x = (TAU * f_in * i as f64 / sr).sin() as f32 * 0.9;
            let y = drv.process([x, x], false);
            if i >= warmup {
                os_buf.push(y[0]);
                naive_buf.push(drive_shape_mode(x, 0.7, DriveMode::Fold));
            }
        }
        // 11 * 3700 = 40700 Hz aliases to 48000 - 40700 = 7300 Hz (below tone LPF 18 kHz!).
        let alias_f = sr - 11.0 * f_in; // 7300 Hz
        let alias_os = dft_mag(&os_buf, alias_f, sr);
        let alias_1x = dft_mag(&naive_buf, alias_f, sr);
        assert!(
            alias_os < alias_1x * 0.45,
            "2x oversampling must suppress foldback aliasing at {alias_f} Hz: os={alias_os:.5} vs 1x={alias_1x:.5}"
        );

        // 3. Verify DriveMode::Tape is also 2x oversampled and suppresses foldback aliasing.
        let mut tape = Drive::new(sr);
        tape.set_parameters(DrivePatch {
            mode: DriveMode::Tape,
            drive: 0.85,
            asymmetry: 0.1,
            tone_hz: 18_000.0,
            output_db: 0.0,
            mix: 1.0,
            block_dc: false,
        });
        tape.reset();
        os_buf.clear();
        naive_buf.clear();
        for i in 0..(warmup + measure) {
            let x = (TAU * f_in * i as f64 / sr).sin() as f32 * 0.9;
            let y = tape.process([x, x], false);
            if i >= warmup {
                os_buf.push(y[0]);
                naive_buf.push(drive_shape_mode_asym(x, 0.85, 0.1, DriveMode::Tape));
            }
        }
        let tape_alias_f = sr - 9.0 * f_in; // 14700 Hz (odd harmonic foldback)
        let tape_os = dft_mag(&os_buf, tape_alias_f, sr);
        let tape_1x = dft_mag(&naive_buf, tape_alias_f, sr);
        assert!(
            tape_os < tape_1x * 0.15,
            "2x Halfband2x must suppress Tape foldback aliasing at {tape_alias_f} Hz: os={tape_os:.6} vs 1x={tape_1x:.6}"
        );

        // 4. Verify Halfband2x preserves flat passband (< 0.02 dB ripple up to 19 kHz @ 44.1 kHz).
        let sr44 = 44_100.0;
        for &freq_hz in &[200.0_f64, 5_000.0, 14_000.0, 18_000.0, 19_000.0] {
            let mut hb = Halfband2x::new();
            let mut in_sq = 0.0_f64;
            let mut out_sq = 0.0_f64;
            for i in 0..4_096 {
                let x = (TAU * freq_hz * i as f64 / sr44).sin();
                let y = hb.process_stereo_with([x, x], |s| s);
                if i >= 1_024 {
                    in_sq += x * x;
                    out_sq += y[0] * y[0];
                }
            }
            let diff_db = crate::level::lin_to_db((out_sq / in_sq).sqrt());
            assert!(
                diff_db.abs() < 0.02,
                "Halfband2x must be flat at {freq_hz} Hz @ 44.1 kHz, got {diff_db:+.4} dB"
            );
        }
    }

    #[test]
    fn drive_mode_transitions_are_click_free_and_bounded() {
        let sr = 48_000.0;
        let modes = [
            DriveMode::Tape,
            DriveMode::HardClip,
            DriveMode::Fold,
            DriveMode::Tape,
            DriveMode::Fold,
            DriveMode::HardClip,
        ];
        // Verify every directed mode transition stays bounded and introduces negligible
        // single-sample discontinuity relative to an unswitched reference on the switch sample.
        for pair in modes.windows(2) {
            let from = pair[0];
            let to = pair[1];
            let mut switched = Drive::new(sr);
            let mut reference = Drive::new(sr);
            let p_from = DrivePatch {
                mode: from,
                drive: 0.8,
                asymmetry: 0.0,
                tone_hz: 10_000.0,
                output_db: 0.0,
                mix: 1.0,
                block_dc: false,
            };
            let p_to = DrivePatch { mode: to, ..p_from };
            switched.set_parameters(p_from);
            reference.set_parameters(p_from);

            let switch_at = 2_400usize;
            for i in 0..4_800 {
                if i == switch_at {
                    switched.set_parameters(p_to);
                }
                let x = (TAU * 180.0 * i as f64 / sr).sin() as f32 * 0.6;
                let y = switched.process([x, x], false);
                let y_ref = reference.process([x, x], false);
                assert!(y[0].is_finite() && y[1].is_finite());
                assert!(y[0].abs() < 1.5 && y[1].abs() < 1.5);
                if i == switch_at {
                    // On the exact switch sample, the 3ms crossfade starts near 0 -> < 0.02 delta!
                    let delta = (y[0] - y_ref[0]).abs();
                    assert!(
                        delta < 0.02,
                        "transition {from:?}->{to:?} clicked on switch sample: delta={delta}"
                    );
                }
            }
        }
    }

    /// The last frame a drive stage gives after `frames` of a steady level.
    fn held(patch: DrivePatch, level: f32, frames: usize) -> [f32; 2] {
        let mut drive = Drive::new(48_000.0);
        drive.set_parameters(patch);
        let mut last = [0.0; 2];
        for _ in 0..frames {
            last = drive.process([level, level], false);
        }
        last
    }

    #[test]
    fn with_no_drive_and_the_tone_open_what_comes_in_goes_out_as_it_came() {
        for mode in DriveMode::ALL {
            let open = DrivePatch {
                mode,
                drive: 0.0,
                asymmetry: 0.0,
                tone_hz: DRIVE_MAX_TONE_HZ,
                output_db: 0.0,
                mix: 1.0,
                block_dc: false,
            };
            // A steady level, which a blocker would let fall away.
            let level = held(open, 0.5, 48_000);
            assert!(
                (level[0] - 0.5).abs() < 1e-4 && level[0] == level[1],
                "{mode:?}: a half was held as {level:?}"
            );
            // A tone near the top of hearing, which a low-pass would turn down. Sixteen
            // frames are one turn of it, so the sums are over whole turns.
            let mut drive = Drive::new(48_000.0);
            drive.set_parameters(open);
            let (mut sent, mut got) = (0.0_f64, 0.0_f64);
            for n in 0..9_600 {
                let turn = std::f64::consts::TAU * 15_000.0 * f64::from(n) / 48_000.0;
                let x = (turn.sin() * 0.5) as f32;
                let y = drive.process([x, x], false);
                if n >= 4_800 {
                    sent += f64::from(x) * f64::from(x);
                    got += f64::from(y[0]) * f64::from(y[0]);
                }
            }
            let change_db = 10.0 * (got / sent).log10();
            assert!(
                change_db.abs() < 0.05,
                "{mode:?}: a 15 kHz tone changed by {change_db} dB"
            );
        }
    }

    /// The mean of a tone through a drive once it has settled: the offset it is left
    /// with.
    fn offset(patch: DrivePatch) -> f64 {
        let mut drive = Drive::new(48_000.0);
        drive.set_parameters(patch);
        let mut sum = 0.0_f64;
        // Two hundred and forty frames are one turn of a 200 Hz tone.
        for n in 0..48_000 {
            let x = ((TAU * 200.0 * f64::from(n) / 48_000.0).sin() * 0.5) as f32;
            let y = drive.process([x, x], false);
            if n >= 24_000 {
                sum += f64::from(y[0]);
            }
        }
        sum / 24_000.0
    }

    #[test]
    fn the_output_level_is_in_decibels_and_held_to_its_range() {
        // One stage, given a steady level and no drive, at one output level after
        // another: what it rests at, over what it was given.
        let mut stage = DriveStage::new(48_000.0, DriveMode::Tape, 18_000.0, false);
        let mut gain_at = |db: f64| {
            let mut last = 0.0;
            for _ in 0..2_000 {
                last = stage.process([0.5; 2], 0.0, 0.0, db, 1.0)[0];
            }
            last / 0.5
        };
        let (low, high) = bounds::OUTPUT_DB.into_inner();
        for (db, heard) in [
            (0.0, 0.0),
            (-6.0, -6.0),
            (3.0, 3.0),
            (-90.0, f64::from(low)),
            (90.0, f64::from(high)),
            // A level with no end is past the end, and what is not a number is the
            // level at rest.
            (f64::NEG_INFINITY, f64::from(low)),
            (f64::INFINITY, f64::from(high)),
            (f64::NAN, 0.0),
        ] {
            let gain = gain_at(db);
            assert!((gain - db_to_lin(heard)).abs() < 1e-6, "{db}: {gain}");
        }
    }

    #[test]
    fn with_no_drive_what_is_heard_goes_out_at_the_level_it_came_in() {
        // The oversampler stays in the path, and its filter is level across the band
        // that is heard, alone or mixed with the sound that came in.
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for mix in [1.0, 0.5] {
                for hz in [30.0, 1_000.0, 10_000.0, 20_000.0] {
                    let mut stage = DriveStage::new(sr, DriveMode::Tape, 18_000.0, false);
                    let frames = sr as usize / 2;
                    let (mut came, mut went) = (0.0, 0.0);
                    for at in 0..frames {
                        let x = 0.5 * (TAU * hz * at as f64 / sr).sin();
                        let y = stage.process([x; 2], 0.0, 0.0, 0.0, mix)[0];
                        if at > frames / 4 {
                            came += x * x;
                            went += y * y;
                        }
                    }
                    let db = 10.0 * (went / came).log10();
                    assert!(db.abs() < 0.05, "{hz} Hz at {sr}, mix {mix}: {db} dB");
                }
            }
        }
    }

    /// What a stage driven hard gives of a steady level once it rests on `mode`.
    fn rested(mode: DriveMode) -> f64 {
        let mut stage = DriveStage::new(48_000.0, mode, 20_000.0, false);
        let mut last = 0.0;
        for _ in 0..2_000 {
            last = stage.process([0.5; 2], 0.9, 0.0, 0.0, 1.0)[0];
        }
        last
    }

    /// The largest step from one frame to the next while a stage driven hard, given a
    /// steady level, is taken through `changes`: each a circuit and the frames it is
    /// then run for.
    fn largest_step(changes: &[(DriveMode, usize)]) -> f64 {
        let mut stage = DriveStage::new(48_000.0, DriveMode::Tape, 20_000.0, false);
        let mut last = 0.0;
        for _ in 0..2_000 {
            last = stage.process([0.5; 2], 0.9, 0.0, 0.0, 1.0)[0];
        }
        let mut largest = 0.0_f64;
        for &(mode, frames) in changes {
            stage.set(mode, 20_000.0, false);
            for _ in 0..frames {
                let next = stage.process([0.5; 2], 0.9, 0.0, 0.0, 1.0)[0];
                largest = largest.max((next - last).abs());
                last = next;
            }
        }
        largest
    }

    #[test]
    fn a_dc_block_that_is_cleared_leaves_the_path_once_its_share_is_silence() {
        // Frames of silence until a stage that was given an offset holds nothing.
        let until_quiet = |blocked: bool| {
            let mut stage = DriveStage::new(48_000.0, DriveMode::Tape, 20_000.0, blocked);
            for _ in 0..4_800 {
                stage.process([0.5; 2], 0.0, 0.0, 0.0, 1.0);
            }
            stage.set(DriveMode::Tape, 20_000.0, false);
            let mut frames = 0;
            while !stage.quiet() {
                stage.process([0.0; 2], 0.0, 0.0, 0.0, 1.0);
                frames += 1;
                assert!(frames < 48_000);
            }
            frames
        };
        let (plain, cleared) = (until_quiet(false), until_quiet(true));
        // The blocker fades out and then holds nothing: the stage is quiet within a
        // sixteenth of a second of one without it, and no sooner than a fiftieth.
        let (fiftieth, sixteenth) = (48_000 / 50, 48_000 / 16);
        assert!(cleared > plain + fiftieth, "{cleared} against {plain}");
        assert!(cleared <= plain + sixteenth, "{cleared} against {plain}");
    }

    #[test]
    fn a_drives_output_level_glides_to_where_it_is_set() {
        let level = DrivePatch {
            mode: DriveMode::Tape,
            drive: 0.0,
            asymmetry: 0.0,
            tone_hz: DRIVE_MAX_TONE_HZ,
            output_db: 0.0,
            mix: 1.0,
            block_dc: false,
        };
        // A steady level through the drive from the frame it last gave: the frame it
        // ends on, and the largest step between two frames on the way.
        fn run(drive: &mut Drive, from: f32, frames: usize) -> (f32, f32) {
            let (mut last, mut largest) = (from, 0.0_f32);
            for _ in 0..frames {
                let next = drive.process([0.2, 0.2], false)[0];
                largest = largest.max((next - last).abs());
                last = next;
            }
            (last, largest)
        }
        let mut drive = Drive::new(48_000.0);
        drive.set_parameters(level);
        let (at, _) = run(&mut drive, 0.0, 4_800);
        assert!((at - 0.2).abs() < 1e-4, "{at}");
        drive.set_parameters(DrivePatch {
            output_db: -12.0,
            ..level
        });
        let (down, step) = run(&mut drive, at, 4_800);
        assert!(
            (f64::from(down) - 0.2 * db_to_lin(-12.0)).abs() < 1e-4,
            "{down}"
        );
        // No frame carries more than a fiftieth of the way.
        assert!(
            step < (at - down) * 0.02,
            "a step of {step} of {at} to {down}"
        );
    }

    #[test]
    fn amounts_past_their_ranges_are_held_to_them_and_what_is_not_a_number_is_none() {
        let through = |mode, drive: f64, asymmetry: f64| {
            let mut stage = DriveStage::new(48_000.0, mode, 20_000.0, false);
            (0..400)
                .map(|i| {
                    let x = (f64::from(i) * 0.05).sin() * 0.8;
                    stage.process([x; 2], drive, asymmetry, 0.0, 1.0)[0]
                })
                .collect::<Vec<_>>()
        };
        for mode in [DriveMode::Tape, DriveMode::HardClip, DriveMode::Fold] {
            assert_eq!(through(mode, 3.0, 0.4), through(mode, 1.0, 0.4), "{mode:?}");
            assert_eq!(
                through(mode, -2.0, 0.4),
                through(mode, 0.0, 0.4),
                "{mode:?}"
            );
            assert_eq!(
                through(mode, f64::NAN, 0.4),
                through(mode, 0.0, 0.4),
                "{mode:?}"
            );
            // An amount with no end is past the end.
            assert_eq!(
                through(mode, f64::INFINITY, 0.4),
                through(mode, 1.0, 0.4),
                "{mode:?}"
            );
            assert_eq!(
                through(mode, 0.6, f64::NEG_INFINITY),
                through(mode, 0.6, -1.0),
                "{mode:?}"
            );
            assert_eq!(through(mode, 0.6, 4.0), through(mode, 0.6, 1.0), "{mode:?}");
            assert_eq!(
                through(mode, 0.6, -4.0),
                through(mode, 0.6, -1.0),
                "{mode:?}"
            );
            assert_eq!(
                through(mode, 0.6, f64::NAN),
                through(mode, 0.6, 0.0),
                "{mode:?}"
            );
            // The ranges are not narrower than that.
            assert_ne!(through(mode, 1.0, 0.4), through(mode, 0.9, 0.4), "{mode:?}");
            assert_ne!(through(mode, 0.6, 1.0), through(mode, 0.6, 0.9), "{mode:?}");
        }
    }

    #[test]
    fn a_change_of_circuit_is_crossed_over_to_however_soon_another_follows() {
        let (tape, clip, fold) = (
            rested(DriveMode::Tape),
            rested(DriveMode::HardClip),
            rested(DriveMode::Fold),
        );
        let apart = (tape - fold)
            .abs()
            .max((tape - clip).abs())
            .max((clip - fold).abs());
        assert!(
            (tape - fold).abs() > 0.05,
            "the circuits differ: {tape} {fold}"
        );
        // No one frame carries more than a two-hundredth of the way between two circuits.
        let gentle = apart * 0.005;

        let once = largest_step(&[(DriveMode::Fold, 2_000)]);
        assert!(once > 0.0 && once < gentle, "{once} of {apart}");
        // It arrives, within a sixty-fourth of a second.
        let mut stage = DriveStage::new(48_000.0, DriveMode::Tape, 20_000.0, false);
        stage.set(DriveMode::Fold, 20_000.0, false);
        let mut last = 0.0;
        for _ in 0..750 {
            last = stage.process([0.5; 2], 0.9, 0.0, 0.0, 1.0)[0];
        }
        assert!((last - fold).abs() < 1e-9, "{last} {fold}");

        // Half a crossover in, it is sent back, or on to a third.
        let half = (0.005 * 48_000.0) as usize;
        let back = largest_step(&[(DriveMode::Fold, half), (DriveMode::Tape, 2_000)]);
        assert!(back < gentle, "{back} of {apart}");
        let on = [
            (DriveMode::Fold, half),
            (DriveMode::HardClip, half),
            (DriveMode::Tape, half),
            (DriveMode::Fold, 4_000),
        ];
        assert!(
            largest_step(&on) < gentle,
            "{} of {apart}",
            largest_step(&on)
        );
    }

    #[test]
    fn an_offset_stays_unless_the_dc_block_is_set() {
        for mode in DriveMode::ALL {
            let even = DrivePatch {
                mode,
                drive: 0.3,
                asymmetry: 0.0,
                tone_hz: DRIVE_MAX_TONE_HZ,
                output_db: 0.0,
                mix: 1.0,
                block_dc: false,
            };
            // A steady level that comes in is the sound's own, and goes on being held.
            let kept = held(even, 0.1, 96_000);
            assert!(kept[0] > 0.05, "{mode:?} let a level fall to {kept:?}");
            // A shape that treats the halves of a wave alike leaves a tone centred.
            assert!(offset(even).abs() < 1e-4, "{mode:?}: {}", offset(even));

            // A lopsided shape leaves it off centre, and that is how it goes out.
            let lopsided = DrivePatch {
                asymmetry: 0.6,
                ..even
            };
            let left = offset(lopsided);
            assert!(left.abs() > 5e-3, "{mode:?} was left with {left}");

            // Set, the block takes out the offset the shape leaves and a level that
            // came in alike.
            let blocked = DrivePatch {
                block_dc: true,
                ..lopsided
            };
            assert!(offset(blocked).abs() < left.abs() / 50.0, "{mode:?}");
            let gone = held(blocked, 0.1, 96_000);
            assert!(gone[0].abs() < 1e-3, "{mode:?} still held {gone:?}");
        }
    }

    #[test]
    fn setting_the_dc_block_fades_it_in_and_clearing_it_fades_it_out() {
        let lopsided = DrivePatch {
            mode: DriveMode::HardClip,
            drive: 0.3,
            asymmetry: 0.6,
            tone_hz: DRIVE_MAX_TONE_HZ,
            output_db: 0.0,
            mix: 1.0,
            block_dc: false,
        };
        // A steady level through the drive from the frame it last gave: the frame it
        // ends on, and the largest step between two frames on the way.
        fn run(drive: &mut Drive, from: f32, frames: usize) -> (f32, f32) {
            let (mut last, mut largest) = (from, 0.0_f32);
            for _ in 0..frames {
                let next = drive.process([0.2, 0.2], false)[0];
                largest = largest.max((next - last).abs());
                last = next;
            }
            (last, largest)
        }
        let mut drive = Drive::new(48_000.0);
        drive.set_parameters(lopsided);
        // Where a steady level settles once the oversampler has filled.
        let (open, _) = run(&mut drive, 0.0, 4_800);
        drive.set_parameters(DrivePatch {
            block_dc: true,
            ..lopsided
        });
        let (blocked, falling) = run(&mut drive, open, 96_000);
        assert!(blocked.abs() < 1e-3, "the block left {blocked}");
        drive.set_parameters(lopsided);
        let (back, rising) = run(&mut drive, blocked, 4_800);
        assert!((back - open).abs() < 1e-4, "{back} came back for {open}");
        // Neither way did a frame move by more than a slow fade moves it.
        let step = falling.max(rising);
        assert!(step < open.abs() * 0.01, "a step of {step} on {open}");
    }

    #[test]
    fn a_dc_block_that_is_cleared_holds_nothing_that_keeps_the_drive_from_resting() {
        use crate::effect::StereoEffect;
        let blocked = DrivePatch {
            mode: DriveMode::HardClip,
            drive: 0.3,
            asymmetry: 0.6,
            tone_hz: DRIVE_MAX_TONE_HZ,
            output_db: 0.0,
            mix: 1.0,
            block_dc: true,
        };
        let mut drive = Drive::new(48_000.0);
        drive.set_parameters(blocked);
        for _ in 0..4_800 {
            drive.process([0.2, 0.2], false);
        }
        drive.set_parameters(DrivePatch {
            block_dc: false,
            ..blocked
        });
        for _ in 0..4_800 {
            drive.process([0.2, 0.2], false);
        }
        assert!(!drive.is_quiet(false), "it rests while a level is held");
        for _ in 0..4_800 {
            drive.process([0.0, 0.0], false);
        }
        assert!(drive.is_quiet(false), "it holds something after silence");
    }

    #[test]
    fn drive_asymmetry_preserves_zero_drive_and_zero_dc_and_introduces_even_harmonics() {
        for mode in DriveMode::ALL {
            for &asym in &[-1.0_f64, -0.5, 0.0, 0.5, 1.0] {
                // Exact identity at drive == 0.0 regardless of asymmetry.
                for &x in &[-0.9, -0.3, 0.0, 0.3, 0.9] {
                    assert_eq!(drive_shape_mode_asym_f64(x, 0.0, asym, mode), x);
                }
                // Exact zero at x == 0.0 for all drive/asymmetry settings (zero DC).
                for &d in &[0.0, 0.25, 0.65, 1.0] {
                    assert_eq!(drive_shape_mode_asym_f64(0.0, d, asym, mode), 0.0);
                }
            }
            // Bit-identical to symmetric drive_shape_mode_f64 when asymmetry == 0.0.
            for &x in &[-0.8, -0.2, 0.2, 0.8] {
                for &d in &[0.15, 0.5, 0.9] {
                    assert_eq!(
                        drive_shape_mode_asym_f64(x, d, 0.0, mode),
                        drive_shape_mode_f64(x, d, mode)
                    );
                }
            }
        }

        // Asymmetry gives every circuit a clear second harmonic of a pure tone, which the
        // DC block, set here, leaves in place while it takes out the offset.
        let sr = 48_000.0;
        let f0 = 200.0;
        for mode in [DriveMode::HardClip, DriveMode::Fold, DriveMode::Tape] {
            let mut drv = Drive::new(sr);
            drv.set_parameters(DrivePatch {
                mode,
                drive: 0.45,
                asymmetry: 0.65,
                tone_hz: 16_000.0,
                output_db: 0.0,
                mix: 1.0,
                block_dc: true,
            });
            drv.reset();
            let warmup = 48_000;
            let measure = 4_800;
            let mut buf = Vec::with_capacity(measure);
            let mut dc_sum = 0.0_f64;
            for i in 0..(warmup + measure) {
                let x = (TAU * f0 * i as f64 / sr).sin() as f32 * 0.45;
                let y = drv.process([x, x], false);
                assert!(y[0].is_finite() && y[0].abs() < 1.5);
                if i >= warmup {
                    buf.push(y[0]);
                    dc_sum += f64::from(y[0]);
                }
            }
            let h1 = dft_mag(&buf, f0, sr);
            let h2 = dft_mag(&buf, f0 * 2.0, sr);
            let dc = (dc_sum / measure as f64).abs();
            assert!(
                h2 > h1 * 0.04,
                "mode={mode:?} asymmetry=+0.65 must produce clear 2nd harmonic: h1={h1:.4} h2={h2:.4}"
            );
            assert!(dc < 2e-3, "mode={mode:?}: the block left an offset of {dc}");
        }
    }

    #[test]
    fn a_soft_knee_passes_what_is_under_it_untouched_and_bends_smoothly_above() {
        // Transparent below knee and odd-symmetric above knee for feedback guard (knee=4, headroom=4).
        for &x in &[-4.0_f64, -2.5, 0.0, 2.5, 4.0] {
            assert_eq!(soft_knee(x, 4.0, 4.0), x);
        }
        for &x in &[-50.0_f64, -8.0, -4.5, 4.5, 8.0, 50.0] {
            let y = soft_knee(x, 4.0, 4.0);
            assert!(
                y.is_finite() && y.abs() > 4.0 && y.abs() <= 8.0,
                "x={x} -> y={y}"
            );
            assert_eq!(y.signum(), x.signum());
            assert!(
                (soft_knee(-x, 4.0, 4.0) + y).abs() < 1e-12,
                "must be odd-symmetric"
            );
        }
        // Check C^1 unit slope across the knee (4.0).
        let eps = 1e-6;
        let slope_left = (soft_knee(4.0, 4.0, 4.0) - soft_knee(4.0 - eps, 4.0, 4.0)) / eps;
        let slope_right = (soft_knee(4.0 + eps, 4.0, 4.0) - soft_knee(4.0, 4.0, 4.0)) / eps;
        assert!((slope_left - 1.0).abs() < 1e-6);
        assert!((slope_right - 1.0).abs() < 1e-6);

        // Non-finite and zero-headroom safety.
        assert_eq!(soft_knee(f64::NAN, 4.0, 4.0), 0.0);
        assert_eq!(soft_knee(f64::INFINITY, 4.0, 4.0), 0.0);
        assert_eq!(soft_knee(10.0, 2.0, 0.0), 2.0);
        assert_eq!(soft_knee(-10.0, 2.0, -1.0), -2.0);
    }

    #[test]
    fn a_drive_too_slight_to_bend_a_wave_is_a_straight_line_that_meets_the_curve() {
        // A soft clip or a tape stage, driven so its gain into the `tanh` is `gain`.
        let shape = |tape: bool, gain: f64, x: f64| {
            if tape {
                let drive = (-1.5 + (2.25 + 50.0 * gain).sqrt()) / 25.0;
                DriveShaperCoeffs::new(Amounts::new(drive, 0.0), DriveMode::Tape).shape(x)
            } else {
                SoftClipCoeffs::new(gain / 5.0).shape(x)
            }
        };
        let (under, over) = (LINE_UNDER * 0.999, LINE_UNDER * 1.001);
        for tape in [false, true] {
            let slope = shape(tape, under, 1.0);
            assert!(slope > 0.99 && slope < 1.0, "tape {tape}: {slope}");
            for x in [-16.0, -1.0, -0.3, 0.0, 0.25, 1.0, 16.0] {
                // Under the figure it is a line through nothing, at any level.
                assert_eq!(shape(tape, under, x), x * slope, "tape {tape} at {x}");
                // Over it, the curve leaves that line by less than a sample can hold.
                let apart = (shape(tape, over, x) - x * slope).abs();
                assert!(
                    apart <= 1e-6 * x.abs().max(1.0),
                    "tape {tape} at {x}: {apart}"
                );
            }
            // At it, a soft clip is the curve.
            if !tape {
                assert_ne!(
                    shape(tape, LINE_UNDER, 16.0),
                    16.0 * shape(tape, LINE_UNDER, 1.0)
                );
            }
            // Well over it, the curve bends.
            let bent = LINE_UNDER * 1e3;
            assert!(shape(tape, bent, 16.0) < 16.0 * shape(tape, bent, 1.0) * (1.0 - 1e-6));
        }
    }

    #[test]
    fn precomputed_shaper_coeffs_match_closed_form_reference_across_all_modes() {
        let ref_soft_clip = |x: f64, drive: f64| -> f64 {
            let x = sanitize_sample(x);
            let d = sanitize_sample(drive).clamp(0.0, 1.0);
            if d <= 0.0 {
                return x;
            }
            let k = d * 5.0;
            let comp = (1.0 + k).powf(-0.22);
            if k < LINE_UNDER {
                x * comp
            } else {
                (k * x).tanh() / k.tanh() * comp
            }
        };
        let ref_drive = |x: f64, drive: f64, asym: f64, mode: DriveMode| -> f64 {
            let x = sanitize_sample(x);
            let d = sanitize_sample(drive).clamp(0.0, 1.0);
            if d <= 0.0 {
                return x;
            }
            let a = sanitize_sample(asym).clamp(-1.0, 1.0);
            let d2 = d * d;
            let env_a = 1.0 - (-5.0 * d).exp();
            match mode {
                DriveMode::Tape => {
                    let k = d * 1.5 + d2 * 12.5;
                    let bias = 0.70 * a * env_a;
                    let comp = (1.0 + k).powf(-0.18);
                    if k < LINE_UNDER {
                        x * comp
                    } else {
                        ((k * x + bias).tanh() - bias.tanh()) / k.tanh() * comp
                    }
                }
                DriveMode::HardClip => {
                    let k = 1.0 + d * 2.5 + d2 * 16.0 + d2 * d * 45.0;
                    let w = 1.0 - (-30.0 * d2).exp();
                    let comp = k.powf(-0.15);
                    let u = k * x;
                    let u_asym = u + (0.24 * a * env_a) * (u * u) / (1.0 + 0.5 * u.abs());
                    let ceil = if u_asym >= 0.0 {
                        1.0 - 0.30 * a * env_a
                    } else {
                        1.0 + 0.30 * a * env_a
                    };
                    let knee = 0.96 * ceil;
                    let clipped = soft_knee(u_asym, knee, (ceil - knee).max(1e-6));
                    x * (1.0 - w) + clipped * comp * w
                }
                DriveMode::Fold => {
                    let k = 1.0 + d * 2.5 + d2 * 14.0;
                    let w = 1.0 - (-30.0 * d2).exp();
                    let fold_scale = 1.0 / (1.0 + 0.5 * env_a);
                    let bias = 0.55 * a * env_a;
                    let folded = (k * x + bias).sin() - bias.sin();
                    x * (1.0 - w) + folded * fold_scale * w
                }
            }
        };

        let xs = [-2.5_f64, -1.0, -0.45, -0.02, 0.0, 0.02, 0.45, 1.0, 2.5];
        let drives = [0.0_f64, 1e-5, 0.15, 0.5, 0.85, 1.0];
        let asyms = [-1.0_f64, -0.4, 0.0, 0.4, 1.0];
        for &d in &drives {
            let sc = SoftClipCoeffs::new(d);
            for &x in &xs {
                let got = sc.shape(x);
                let expected = ref_soft_clip(x, d);
                assert!(
                    (got - expected).abs() <= 1e-13,
                    "SoftClipCoeffs mismatch d={d} x={x}: got={got} expected={expected}"
                );
            }
            for mode in [DriveMode::Tape, DriveMode::HardClip, DriveMode::Fold] {
                for &a in &asyms {
                    let dc = DriveShaperCoeffs::new(Amounts::new(d, a), mode);
                    for &x in &xs {
                        let got = dc.shape(x);
                        let expected = ref_drive(x, d, a, mode);
                        assert!(
                            (got - expected).abs() <= 1e-13,
                            "DriveShaperCoeffs mismatch mode={mode:?} d={d} a={a} x={x}: got={got} expected={expected}"
                        );
                    }
                }
            }
        }
        assert_eq!(SoftClipCoeffs::new(f64::NAN).shape(0.5), 0.5);
        // A drive with no end is all of it, and one with no end below is none.
        assert_eq!(
            SoftClipCoeffs::new(f64::INFINITY).shape(0.5),
            SoftClipCoeffs::new(1.0).shape(0.5)
        );
        assert_eq!(SoftClipCoeffs::new(f64::NEG_INFINITY).shape(0.5), 0.5);
        assert_ne!(SoftClipCoeffs::new(1.0).shape(0.5), 0.5);
        assert_eq!(
            DriveShaperCoeffs::new(Amounts::new(f64::NAN, 0.5), DriveMode::Tape).shape(0.5),
            0.5
        );
    }

    #[test]
    fn parallel_drive_is_phase_aligned_with_flat_response_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            // 1. Halfband2xDryAlign vs Halfband2x identity parallel 50/50 sum stays flat (< 0.02 dB)
            //    all the way up to 0.42 * sr (zero allpass comb cancellation).
            for &frac in &[0.005_f64, 0.05, 0.12, 0.22, 0.32, 0.40, 0.42] {
                let freq = sr * frac;
                let mut hb = Halfband2x::new();
                let mut align = Halfband2xDryAlign::new();
                let mut in_sq = 0.0_f64;
                let mut sum_sq = 0.0_f64;
                for i in 0..4_096 {
                    let x = (TAU * freq * i as f64 / sr).sin();
                    let w = hb.process_stereo_with([x, x], |s| s);
                    let d = align.process_stereo([x, x]);
                    let mix = 0.5 * (d[0] + w[0]);
                    if i >= 1_024 {
                        in_sq += x * x;
                        sum_sq += mix * mix;
                    }
                }
                let gain_db = crate::level::lin_to_db((sum_sq / in_sq).sqrt());
                assert!(
                    gain_db.abs() < 0.02,
                    "sr={sr} freq={freq:.0} Hz: Halfband2xDryAlign parallel sum drifted {gain_db:+.4} dB"
                );
                assert!(!align.quiet());
                align.reset();
                assert!(align.quiet());
            }

            // 2. Full Drive insert at drive=0.0, mix=0.5, tone_hz=18 kHz stays smooth without comb notches.
            for &freq in &[200.0_f64, 1_000.0, 4_000.0, 8_000.0, 12_000.0, 16_000.0] {
                if freq > sr * 0.40 {
                    continue;
                }
                let mut drv = Drive::new(sr);
                drv.set_parameters(DrivePatch {
                    mode: DriveMode::Tape,
                    drive: 0.0,
                    asymmetry: 0.0,
                    tone_hz: DRIVE_MAX_TONE_HZ,
                    output_db: 0.0,
                    mix: 0.5,
                    block_dc: false,
                });
                let warmup = (sr * 0.05) as usize;
                let measure = (sr * 0.05) as usize;
                let mut in_sq = 0.0_f64;
                let mut out_sq = 0.0_f64;
                for i in 0..(warmup + measure) {
                    let x = (TAU * freq * i as f64 / sr).sin() as f32 * 0.5;
                    let y = drv.process([x, x], false);
                    if i >= warmup {
                        in_sq += f64::from(x) * f64::from(x);
                        out_sq += f64::from(y[0]) * f64::from(y[0]);
                    }
                }
                let gain_db = crate::level::lin_to_db((out_sq / in_sq).sqrt());
                assert!(
                    gain_db > -2.0 && gain_db < 0.2,
                    "sr={sr} freq={freq:.0} Hz: parallel Drive(drive=0, mix=0.5) combed to {gain_db:+.2} dB"
                );
            }
        }
    }

    #[test]
    fn drive_tone_smooths_logarithmically_and_bypass_idles_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut drv = Drive::new(sr);
            assert!(drv.is_idle());
            let start_hz = 800.0_f32;
            let target_hz = 12_800.0_f32;
            let base = DrivePatch {
                mode: DriveMode::Tape,
                drive: 0.6,
                asymmetry: 0.2,
                tone_hz: start_hz,
                output_db: 0.0,
                mix: 0.75,
                block_dc: false,
            };
            drv.set_parameters(base);
            let _ = drv.process([0.3, -0.3], false);
            assert!(!drv.is_idle());
            assert!((drv.tone_hz_current() - f64::from(start_hz)).abs() < 1e-6);

            let swept = DrivePatch {
                tone_hz: target_hz,
                ..base
            };
            drv.set_parameters(swept);

            // At t = tau * ln(2) (tau = 4 ms), LogSmoother sits at geometric mean sqrt(800 * 12800) = 3200 Hz.
            let half_frames = (0.004 * 2.0_f64.ln() * sr).round() as usize;
            let mut prev = drv.tone_hz_current();
            for _ in 0..half_frames {
                let y = drv.process([0.2, -0.2], false);
                assert!(y[0].is_finite() && y[1].is_finite());
                let cur = drv.tone_hz_current();
                assert!(cur >= prev - 1e-9 && cur <= f64::from(target_hz) + 1e-6);
                prev = cur;
            }
            let geo_mean = (f64::from(start_hz) * f64::from(target_hz)).sqrt();
            assert!(
                (drv.tone_hz_current() - geo_mean).abs() / geo_mean < 0.05,
                "sr={sr}: expected log midpoint ~{geo_mean:.1} Hz, got {:.1} Hz",
                drv.tone_hz_current()
            );

            for _ in 0..((sr * 0.15) as usize) {
                let _ = drv.process([0.2, -0.2], false);
            }
            assert!(
                (drv.tone_hz_current() - f64::from(target_hz)).abs() < 1e-2,
                "sr={sr}: tone_hz did not settle to {target_hz}, got {}",
                drv.tone_hz_current()
            );

            // Bypass fades cleanly to idle and clears oversampler/filter state.
            for _ in 0..((sr * 0.03) as usize) {
                let y = drv.process([0.4, -0.4], true);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
            assert!(drv.is_idle(), "sr={sr}: bypassed Drive must idle");
            assert_eq!(drv.process([0.4, -0.4], true), [0.4, -0.4]);

            // Repeated NaN patches sanitize deterministically without poisoning state.
            let nan_patch = DrivePatch {
                mode: DriveMode::Tape,
                drive: f32::NAN,
                asymmetry: f32::NAN,
                tone_hz: f32::NAN,
                output_db: f32::NAN,
                mix: f32::NAN,
                block_dc: false,
            };
            drv.set_parameters(nan_patch);
            drv.set_parameters(nan_patch);
            let y = drv.process([0.5, -0.5], false);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
    }

    #[test]
    fn a_change_of_circuit_is_crossed_over_to_however_little_it_is_driven() {
        for drive in [0.05, 0.2, 0.5] {
            let mut stage = DriveStage::new(48_000.0, DriveMode::Tape, 20_000.0, false);
            let mut last = 0.0;
            for _ in 0..2_000 {
                last = stage.process([0.5; 2], drive, 0.0, 0.0, 1.0)[0];
            }
            let tape = last;
            stage.set(DriveMode::Fold, 20_000.0, false);
            let mut largest = 0.0_f64;
            for _ in 0..2_000 {
                let next = stage.process([0.5; 2], drive, 0.0, 0.0, 1.0)[0];
                largest = largest.max((next - last).abs());
                last = next;
            }
            let apart = (last - tape).abs();
            assert!(
                apart > 1e-3,
                "the circuits differ at {drive}: {tape} {last}"
            );
            // No one frame carries more than a two-hundredth of the way between them.
            assert!(largest < apart * 0.005, "{drive}: {largest} of {apart}");
        }
    }
}
