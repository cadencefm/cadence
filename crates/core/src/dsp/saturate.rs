//! Continuous zero-pop saturation waveshapers, voice safety guard, and Cadence's
//! multi-mode `Drive` insert processor (`Tape` / `HardClip` / `Fold`, with zero-alloc
//! 4× oversampling of the driven component).
//!
//! All waveshapers satisfy exact identity `f(x, 0.0) == x` with smooth continuity
//! across `drive ∈ [0.0, 1.0]` for click-free drive automation from zero.

mod circuit;
use crate::dsp::math::{
    control_stride_last_tick, control_stride_mask, db_to_lin, db_to_lin_f64, flush_denormal_f64,
    mix_stereo_f64, one_pole_coeff_ms, sanitize_clamp_f64, sanitize_frame, sanitize_sample,
    sanitize_sample_f64, sanitize_sample_rate, BypassFader, BypassStep, LogSmoother, Smoother,
};
use crate::mixer::{DriveMode, DrivePatch};
use circuit::{DriveCircuit, DriveFrame};
mod voice;
pub use voice::VoiceDrive;

/// The Drive and Mix controls share a short time constant. This also
/// bounds the time to return to the dry endpoint after automation.
const DRIVE_SMOOTH_MS: f32 = 2.0;

/// Minimum post-shaper tone low-pass cutoff in Hz shared by `Drive` and `DriveModule`.
pub const DRIVE_MIN_TONE_HZ: f32 = 600.0;
/// Maximum post-shaper tone low-pass cutoff in Hz shared by `Drive` and `DriveModule`.
pub const DRIVE_MAX_TONE_HZ: f32 = 18_000.0;
/// Minimum post-shaper output trim in dB shared by `Drive` and `DriveModule`.
pub const DRIVE_MIN_OUTPUT_DB: f32 = -12.0;
/// Maximum post-shaper output trim in dB shared by `Drive` and `DriveModule`.
pub const DRIVE_MAX_OUTPUT_DB: f32 = 6.0;

/// Precomputed parameter-only coefficients for [`soft_clip_drive_f64`], avoiding
/// redundant per-sample `powf` and `tanh(k)` calls across stereo channels and steady-state frames.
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
        let d = sanitize_sample_f64(drive).clamp(0.0, 1.0);
        if d <= 0.0 {
            return Self::BYPASS;
        }
        let k = d * 5.0;
        let comp = (1.0 + k).powf(-0.22);
        if k < 1e-4 {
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
        let x = sanitize_sample_f64(x);
        if self.bypass {
            return x;
        }
        if self.linear_only {
            return x * self.scale;
        }
        (self.k * x).tanh() * self.scale
    }
}

/// Symmetric soft-clipping saturator in `f64` for synth voices and filter pre-drive.
///
/// Satisfies `soft_clip_drive_f64(x, 0.0) == x` exactly, is `C^∞` smooth across
/// `drive ∈ [0.0, 1.0]`, odd-symmetric (zero DC offset), and strictly bounded.
#[inline]
pub fn soft_clip_drive_f64(x: f64, drive: f64) -> f64 {
    SoftClipCoeffs::new(drive).shape(x)
}

/// Symmetric soft-clipping saturator (`f32` wrapper over [`soft_clip_drive_f64`]).
#[inline]
pub fn soft_clip_drive(x: f32, drive: f32) -> f32 {
    soft_clip_drive_f64(f64::from(x), f64::from(drive)) as f32
}

/// Split the transfer into a direct component and a driven curve. Only
/// the latter is oversampled and filtered. Both the visualizer and audio
/// path use the same proportion and gain compensation.
#[derive(Clone, Copy, Debug)]
pub struct DriveShaperCoeffs {
    weight: f64,
    curve: Curve,
}

#[derive(Clone, Copy, Debug)]
enum Curve {
    Linear(f64),
    Tape {
        k: f64,
        bias: f64,
        offset: f64,
        scale: f64,
        direct: f64,
    },
    HardClip {
        k: f64,
        scale: f64,
        quad: f64,
        skew: f64,
    },
    Fold {
        k: f64,
        bias: f64,
        offset: f64,
        scale: f64,
    },
}

impl DriveShaperCoeffs {
    const BYPASS: Self = Self {
        weight: 0.0,
        curve: Curve::Linear(1.0),
    };

    #[inline]
    pub fn new(drive: f64, asymmetry: f64, mode: DriveMode) -> Self {
        let d = sanitize_sample_f64(drive).clamp(0.0, 1.0);
        if d == 0.0 {
            return Self::BYPASS;
        }
        let a = sanitize_sample_f64(asymmetry).clamp(-1.0, 1.0);
        let d2 = d * d;
        let env = -(-5.0 * d).exp_m1();
        let skew = a * env;
        let (weight, curve) = match mode {
            DriveMode::Tape => {
                let k = d * 1.5 + d2 * 12.5;
                let bias = 0.08 * d2 + 0.70 * skew;
                let comp = (1.0 + k).powf(-0.18);
                // Solve f(x) = (1-w)x + w·curve(x) for the compensated
                // tape transfer. exp_m1 preserves precision near the origin.
                let w = -(-k).exp_m1();
                let curve = if k < 1e-4 {
                    Curve::Linear(1.0 + (comp - 1.0) / w)
                } else {
                    Curve::Tape {
                        k,
                        bias,
                        offset: bias.tanh(),
                        scale: comp / (w * k.tanh()),
                        direct: 1.0 - 1.0 / w,
                    }
                };
                (w, curve)
            }
            DriveMode::HardClip | DriveMode::Fold => {
                let w = -(-30.0 * d2).exp_m1();
                let curve = if mode == DriveMode::HardClip {
                    let k = 1.0 + d * 2.5 + d2 * 16.0 + d2 * d * 45.0;
                    Curve::HardClip {
                        k,
                        scale: k.powf(-0.15),
                        quad: 0.24 * skew,
                        skew: 0.30 * skew,
                    }
                } else {
                    let bias = 0.55 * skew;
                    Curve::Fold {
                        k: 1.0 + d * 2.5 + d2 * 14.0,
                        bias,
                        offset: bias.sin(),
                        scale: 1.0 / (1.0 + 0.5 * env),
                    }
                };
                (w, curve)
            }
        };
        Self { weight, curve }
    }

    #[inline]
    pub fn shape(self, x: f64) -> f64 {
        let x = sanitize_sample_f64(x);
        x * (1.0 - self.weight) + self.driven(x) * self.weight
    }

    #[inline]
    fn driven(self, x: f64) -> f64 {
        match self.curve {
            Curve::Linear(gain) => x * gain,
            Curve::Tape {
                k,
                bias,
                offset,
                scale,
                direct,
            } => x * direct + ((k * x + bias).tanh() - offset) * scale,
            Curve::HardClip {
                k,
                scale,
                quad,
                skew,
            } => {
                let u = k * x;
                let biased = if quad == 0.0 {
                    u
                } else {
                    u + quad * (u * u) / (1.0 + 0.5 * u.abs())
                };
                let ceil = if biased >= 0.0 {
                    1.0 - skew
                } else {
                    1.0 + skew
                };
                let knee = 0.96 * ceil;
                soft_knee_guard_f64(biased, knee, ceil - knee) * scale
            }
            Curve::Fold {
                k,
                bias,
                offset,
                scale,
            } => ((k * x + bias).sin() - offset) * scale,
        }
    }
}

/// Single-point-of-truth waveshaper in `f64` for all [`DriveMode`] circuits with
/// continuous bipolar `asymmetry ∈ [-1.0, 1.0]`, shared by both real-time
/// [`Drive::process`] and UI transfer plots ([`drive_transfer_sample`]).
///
/// - [`DriveMode::Tape`]: Warm asymmetric tube/tape saturation (`0 -> 14×` overdrive);
///   `asymmetry` shifts cathode/tape bias for controllable 2nd + 4th even harmonics.
/// - [`DriveMode::HardClip`]: Aggressive op-amp/diode hard clipper (`1× -> 64.5×` = `+36 dB`
///   overdrive) with a tight `C²` `tanh` knee at `0.96`, smooth zero-pop onset from linear `x`,
///   and `k^(-0.15)` output compensation; `asymmetry` introduces smooth pre-clip diode curvature
///   and asymmetric `+/-` clip rails (like 1 vs 2 anti-parallel diodes).
/// - [`DriveMode::Fold`]: West-Coast sine wavefolder (`k = 1 + 2.5 d + 14 d^2`);
///   `asymmetry` adds wavefolder symmetry offset for rich even-harmonic folding.
///
/// Every mode satisfies exact `drive_shape_mode_asym_f64(x, 0.0, asym, mode) == x`,
/// `drive_shape_mode_asym_f64(0.0, d, asym, mode) == 0.0`, and bit-identical output to
/// symmetric operation when `asymmetry == 0.0`.
#[inline]
pub fn drive_shape_mode_asym_f64(x: f64, drive: f64, asymmetry: f64, mode: DriveMode) -> f64 {
    DriveShaperCoeffs::new(drive, asymmetry, mode).shape(x)
}

/// Multi-mode saturation waveshaper with asymmetry (`f32` wrapper over [`drive_shape_mode_asym_f64`]).
#[inline]
pub fn drive_shape_mode_asym(x: f32, drive: f32, asymmetry: f32, mode: DriveMode) -> f32 {
    drive_shape_mode_asym_f64(f64::from(x), f64::from(drive), f64::from(asymmetry), mode) as f32
}

/// Single-point-of-truth symmetric waveshaper in `f64` (`asymmetry = 0.0`), delegating
/// directly to [`drive_shape_mode_asym_f64`].
#[inline]
pub fn drive_shape_mode_f64(x: f64, drive: f64, mode: DriveMode) -> f64 {
    drive_shape_mode_asym_f64(x, drive, 0.0, mode)
}

/// Multi-mode saturation waveshaper (`f32` wrapper over [`drive_shape_mode_f64`]).
#[inline]
pub fn drive_shape_mode(x: f32, drive: f32, mode: DriveMode) -> f32 {
    drive_shape_mode_f64(f64::from(x), f64::from(drive), mode) as f32
}

/// Asymmetric analog-style tube/tape waveshaper in `f64` (2nd + odd harmonics),
/// delegating directly to [`drive_shape_mode_f64`] in [`DriveMode::Tape`].
#[inline]
pub fn asymmetric_drive_shape_f64(x: f64, drive: f64) -> f64 {
    drive_shape_mode_f64(x, drive, DriveMode::Tape)
}

/// Asymmetric analog-style waveshaper (`f32` wrapper over [`asymmetric_drive_shape_f64`]).
#[inline]
pub fn asymmetric_drive_shape(x: f32, drive: f32) -> f32 {
    asymmetric_drive_shape_f64(f64::from(x), f64::from(drive)) as f32
}

/// Transparent `C¹`-continuous soft-knee safety guard (`f64`).
///
/// Passes inputs with `|x| <= knee` bit-identically untouched, then compresses
/// overshoot smoothly via `tanh` into `(-knee - headroom, knee + headroom)`
/// with unit slope at `|x| == knee`. Non-finite inputs return `0.0`.
///
/// Strictly for per-voice anti-blowup or feedback-loop bounding; NEVER use
/// behind a Master bus or Limiter!
#[inline]
pub fn soft_knee_guard_f64(x: f64, knee: f64, headroom: f64) -> f64 {
    let x = sanitize_sample_f64(x);
    let knee = if knee.is_finite() { knee.max(0.0) } else { 0.0 };
    let a = x.abs();
    if a <= knee {
        return x;
    }
    if !headroom.is_finite() || headroom <= 0.0 {
        return x.signum() * knee;
    }
    x.signum() * (knee + headroom * ((a - knee) / headroom).tanh())
}

/// Linear pass-through knee of [`voice_guard_f64`] (`4.0`, `+12.04 dBFS`), allowing
/// voice `Out.gain_db` up to `+12 dB`, stereo spread, hard pan, resonant filter peaks,
/// and feedback loops to flow unclipped into the 32-bit float mixer bus.
pub const VOICE_GUARD_KNEE: f64 = 4.0;

/// Soft-knee compression headroom above [`VOICE_GUARD_KNEE`] (`4.0`).
pub const VOICE_GUARD_HEADROOM: f64 = 4.0;

/// Strict asymptotic anti-blowup ceiling of [`voice_guard_f64`] (`8.0`).
pub const VOICE_GUARD_CEILING: f64 = VOICE_GUARD_KNEE + VOICE_GUARD_HEADROOM;

/// Transparent `C¹`-continuous per-voice and feedback-loop anti-blowup safety guard (`f64`).
///
/// Passes inputs inside `[-VOICE_GUARD_KNEE, VOICE_GUARD_KNEE]` (`[-4.0, 4.0]`, `+12.04 dBFS`)
/// bit-identically untouched, then smoothly compresses extreme overshoots into
/// `(-VOICE_GUARD_CEILING, VOICE_GUARD_CEILING)` (`(-8.0, 8.0)`). Non-finite inputs return `0.0`.
///
/// Strictly for per-voice / feedback-loop anti-blowup; NEVER use behind a Master bus or Limiter!
#[inline]
pub fn voice_guard_f64(x: f64) -> f64 {
    soft_knee_guard_f64(x, VOICE_GUARD_KNEE, VOICE_GUARD_HEADROOM)
}

/// Pure transfer sample for UI visualizers matching the `Drive` insert DSP exactly
/// across all [`DriveMode`] variants (ignoring frequency-dependent tone filtering
/// and DC blocking).
#[inline]
pub fn drive_transfer_sample(x: f32, patch: &DrivePatch) -> f32 {
    let x = sanitize_sample(x);
    let def = DrivePatch::default();
    let (out_lo, out_hi) = crate::mixer::EffectParam::Output.range();
    let active = patch.driven();
    let shaped = if active {
        drive_shape_mode_asym(x, patch.drive, patch.asymmetry, patch.mode)
    } else {
        x
    };
    let out_gain = db_to_lin(crate::dsp::math::sanitize_clamp_f32(
        patch.output_db,
        out_lo,
        out_hi,
        def.output_db,
    ));
    if !active && out_gain == 1.0 {
        return x;
    }
    let mix = patch.wet_mix();
    crate::dsp::math::mix_stereo_f32([x; 2], [shaped * out_gain; 2], mix)[0]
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
        for i in 0..2 {
            let a = coeffs[i];
            let y = a * x + state[i];
            state[i] = flush_denormal_f64(x - a * y);
            x = y;
        }
        x
    }

    /// Upsample one mono base-rate sample (channel 0) into `(even, odd)` double-rate samples.
    #[inline]
    pub fn upsample_mono(&mut self, input: f64) -> (f64, f64) {
        let x0 = sanitize_sample_f64(input);
        let even = Self::cascade(&mut self.up_a0[0], &HALFBAND_A0, x0);
        let odd = Self::cascade(&mut self.up_a1[0], &HALFBAND_A1, x0);
        (even, odd)
    }

    /// Upsample one stereo base-rate frame into `(even, odd)` double-rate frames.
    #[inline]
    pub fn upsample_stereo(&mut self, input: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let x0 = sanitize_sample_f64(input[0]);
        let x1 = sanitize_sample_f64(input[1]);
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
        let e0 = sanitize_sample_f64(even[0]);
        let e1 = sanitize_sample_f64(even[1]);
        let o0 = sanitize_sample_f64(odd[0]);
        let o1 = sanitize_sample_f64(odd[1]);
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
    pub fn process_stereo_with(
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

/// Stereo saturator with smooth parameter and mode changes. The insert
/// and [`VoiceDrive`] share the same direct path and oversampled circuit.
pub struct Drive {
    sample_rate: f64,
    drive: Smoother,
    asymmetry: Smoother,
    output_gain: Smoother,
    mix: Smoother,
    tone_hz: LogSmoother,
    tone_coeff: f64,
    bypass: BypassFader,
    circuit: DriveCircuit,
    last_patch: DrivePatch,
    has_processed: bool,
    ctrl_count: u32,
    ctrl_mask: u32,
}

impl Drive {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let default = DrivePatch::default();
        let init_drive = f64::from(sanitize_sample(default.drive).clamp(0.0, 1.0));
        let init_asym = f64::from(sanitize_sample(default.asymmetry).clamp(-1.0, 1.0));
        let init_tone = f64::from(default.tone_hz);
        let mut d = Self {
            sample_rate: sr,
            drive: Smoother::new(init_drive, DRIVE_SMOOTH_MS, sr),
            asymmetry: Smoother::new(init_asym, 4.0, sr),
            output_gain: Smoother::new(db_to_lin_f64(f64::from(default.output_db)), 4.0, sr),
            mix: Smoother::new(f64::from(default.mix), DRIVE_SMOOTH_MS, sr),
            tone_hz: LogSmoother::new_clamped(
                init_tone,
                f64::from(DRIVE_MIN_TONE_HZ),
                f64::from(DRIVE_MAX_TONE_HZ),
            ),
            tone_coeff: one_pole_coeff_ms(4.0, sr),
            bypass: BypassFader::new(sr),
            circuit: DriveCircuit::new(sr, init_tone),
            last_patch: default,
            has_processed: false,
            ctrl_count: 0,
            ctrl_mask: control_stride_mask(sr, 6_000.0),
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
        self.tone_hz.current()
    }

    pub fn reset(&mut self) {
        self.circuit.reset();
        self.drive.snap(self.drive.target());
        self.asymmetry.snap(self.asymmetry.target());
        self.output_gain.snap(self.output_gain.target());
        self.mix.snap(self.mix.target());
        self.tone_hz.snap_to_target();
        self.circuit
            .set_tone(self.sample_rate, self.tone_hz.current());
        self.bypass.reset();
        self.has_processed = false;
        self.ctrl_count = 0;
    }

    pub fn set_parameters(&mut self, patch: DrivePatch) {
        let def = DrivePatch::default();
        let (drv_lo, drv_hi) = crate::mixer::EffectParam::Drive.range();
        let (asym_lo, asym_hi) = crate::mixer::EffectParam::Asymmetry.range();
        let (out_lo, out_hi) = crate::mixer::EffectParam::Output.range();
        let (tone_lo, tone_hi) = crate::mixer::EffectParam::Tone.range();
        let drive = sanitize_clamp_f64(
            f64::from(patch.drive),
            f64::from(drv_lo),
            f64::from(drv_hi),
            f64::from(def.drive),
        );
        let asym = sanitize_clamp_f64(
            f64::from(patch.asymmetry),
            f64::from(asym_lo),
            f64::from(asym_hi),
            f64::from(def.asymmetry),
        );
        let out_db = sanitize_clamp_f64(
            f64::from(patch.output_db),
            f64::from(out_lo),
            f64::from(out_hi),
            f64::from(def.output_db),
        );
        let mix = f64::from(patch.wet_mix());
        let tone = sanitize_clamp_f64(
            f64::from(patch.tone_hz),
            f64::from(tone_lo),
            f64::from(tone_hi),
            f64::from(def.tone_hz),
        );
        let sanitized = DrivePatch {
            mode: patch.mode,
            drive: drive as f32,
            asymmetry: asym as f32,
            tone_hz: tone as f32,
            output_db: out_db as f32,
            mix: mix as f32,
        };
        if self.has_processed && sanitized == self.last_patch {
            return;
        }
        self.last_patch = sanitized;
        let out_gain = db_to_lin_f64(out_db);
        if !self.has_processed {
            self.drive.snap(drive);
            self.asymmetry.snap(asym);
            self.output_gain.snap(out_gain);
            self.mix.snap(mix);
            self.tone_hz.snap(tone);
            self.circuit.set_tone(self.sample_rate, tone);
        } else {
            self.drive.set_target(drive);
            self.asymmetry.set_target(asym);
            self.output_gain.set_target(out_gain);
            self.mix.set_target(mix);
            self.tone_hz.set_target(tone);
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed);
        self.drive.advance_silent(frames);
        self.asymmetry.advance_silent(frames);
        self.output_gain.advance_silent(frames);
        self.mix.advance_silent(frames);
        self.circuit.advance_silent(self.last_patch.mode, frames);
        if let Some(last_tick) = control_stride_last_tick(self.ctrl_count, self.ctrl_mask, frames) {
            self.tone_hz.advance_silent(self.tone_coeff, last_tick + 1);
            self.circuit
                .set_tone(self.sample_rate, self.tone_hz.current());
            let rem = frames - 1 - last_tick;
            if rem > 0 {
                self.tone_hz.advance_silent(self.tone_coeff, rem);
            }
        } else {
            self.tone_hz.advance_silent(self.tone_coeff, frames);
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(frames as u32) & self.ctrl_mask;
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
                self.circuit.reset();
                self.bypass.mark_idle();
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::Active(w) => w,
        };

        let drv = self.drive.next();
        let asym = self.asymmetry.next();
        let out_g = self.output_gain.next();
        let mix = self.mix.next();
        let tone = self.tone_hz.step(self.tone_coeff);
        if self.ctrl_count == 0 {
            self.circuit.set_tone(self.sample_rate, tone);
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(1) & self.ctrl_mask;

        let dry64 = [f64::from(dry[0]), f64::from(dry[1])];
        let active_out = self.circuit.process(
            dry64,
            DriveFrame {
                drive: drv,
                asymmetry: asym,
                mode: self.last_patch.mode,
                gain: out_g,
                mix,
            },
            0.0,
        );
        let out = mix_stereo_f64(dry64, active_out, bypass_w);
        [out[0] as f32, out[1] as f32]
    }
}

impl crate::dsp::StereoEffect for Drive {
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
        self.bypass.is_settled_for(bypassed) && (bypassed || self.circuit.quiet())
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Drive::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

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
            assert_eq!(asymmetric_drive_shape(x, 0.0), x);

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
        // Tape is asymmetric (even harmonics), while HardClip & Fold are strictly odd-symmetric (zero DC).
        let pos = asymmetric_drive_shape(0.7, 0.9);
        let neg = asymmetric_drive_shape(-0.7, 0.9);
        assert!(
            (pos + neg).abs() > 0.01,
            "expected Tape asymmetric 2nd harmonic: pos={pos}, neg={neg}"
        );
        for mode in [DriveMode::HardClip, DriveMode::Fold] {
            for &d in &[0.2, 0.5, 0.85, 1.0] {
                for &x in &[0.05, 0.25, 0.7, 1.0] {
                    let p = drive_shape_mode_f64(x, d, mode);
                    let n = drive_shape_mode_f64(-x, d, mode);
                    assert!(
                        (p + n).abs() < 1e-12,
                        "{mode:?} must be strictly odd-symmetric: d={d} x={x} p={p} n={n}"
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
    fn voice_guard_is_transparent_to_knee_c1_continuous_and_bounded_inside_ceiling() {
        assert_eq!(VOICE_GUARD_KNEE, 4.0);
        assert_eq!(VOICE_GUARD_HEADROOM, 4.0);
        assert_eq!(VOICE_GUARD_CEILING, 8.0);

        // Exact bit-identical pass-through across [-4.0, 4.0].
        for &x in &[
            -VOICE_GUARD_KNEE,
            -3.99,
            -2.5,
            -1.0,
            -0.5,
            0.0,
            0.5,
            1.0,
            2.5,
            3.99,
            VOICE_GUARD_KNEE,
        ] {
            assert_eq!(voice_guard_f64(x), x);
        }

        // C^1 unit slope across both +VOICE_GUARD_KNEE (+4.0) and -VOICE_GUARD_KNEE (-4.0).
        let eps = 1e-6;
        for &knee_pt in &[-VOICE_GUARD_KNEE, VOICE_GUARD_KNEE] {
            let slope_left = (voice_guard_f64(knee_pt) - voice_guard_f64(knee_pt - eps)) / eps;
            let slope_right = (voice_guard_f64(knee_pt + eps) - voice_guard_f64(knee_pt)) / eps;
            assert!(
                (slope_left - 1.0).abs() < 1e-6,
                "knee={knee_pt}: left slope={slope_left}"
            );
            assert!(
                (slope_right - 1.0).abs() < 1e-6,
                "knee={knee_pt}: right slope={slope_right}"
            );
        }

        // Smooth odd-symmetric compression strictly inside (-8.0, 8.0).
        for &x in &[-50.0_f64, -16.0, -8.0, -4.5, 4.5, 8.0, 16.0, 50.0] {
            let y = voice_guard_f64(x);
            assert!(
                y.is_finite() && y.abs() > VOICE_GUARD_KNEE && y.abs() < VOICE_GUARD_CEILING,
                "x={x} -> y={y}"
            );
            assert_eq!(y.signum(), x.signum());
            assert_eq!(voice_guard_f64(-x), -y);
        }
        for &extreme in &[-1e6_f64, 1e6] {
            let y = voice_guard_f64(extreme);
            assert!(y.is_finite() && y.abs() <= VOICE_GUARD_CEILING);
            assert_eq!(y.signum(), extreme.signum());
        }

        // Non-finite inputs sanitize to 0.0.
        assert_eq!(voice_guard_f64(f64::NAN), 0.0);
        assert_eq!(voice_guard_f64(f64::INFINITY), 0.0);
        assert_eq!(voice_guard_f64(f64::NEG_INFINITY), 0.0);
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
    fn fold_transfer_reverses_direction_and_crosses_zero() {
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
    }

    #[test]
    fn oversampling_suppresses_foldback_with_tone_fully_open() {
        // Use whole cycles. None of the first six harmonics coincide with
        // the alias bins tested below. Tone must not mask the aliases.
        let sr = 48_000.0;
        let f_in = 3_700.0;
        for (mode, drive, asymmetry, order, limit) in [
            (DriveMode::Tape, 0.85, 0.1, 9.0, 0.15),
            (DriveMode::Fold, 0.7, 0.0, 11.0, 0.45),
            (DriveMode::HardClip, 0.85, 0.0, 9.0, 0.15),
        ] {
            let mut fx = Drive::new(sr);
            fx.set_parameters(DrivePatch {
                mode,
                drive,
                asymmetry,
                tone_hz: DRIVE_MAX_TONE_HZ,
                output_db: 0.0,
                mix: 1.0,
            });
            let mut processed = Vec::with_capacity(4800);
            let mut direct = Vec::with_capacity(4800);
            for i in 0..14400 {
                let x = (TAU * f_in * f64::from(i) / sr).sin() as f32 * 0.9;
                let y = fx.process([x; 2], false);
                if i >= 9600 {
                    processed.push(y[0]);
                    direct.push(drive_shape_mode_asym(x, drive, asymmetry, mode));
                }
            }
            let alias = sr - order * f_in;
            let reference = dft_mag(&direct, alias, sr);
            let measured = dft_mag(&processed, alias, sr);
            assert!(
                reference > 1e-4 && measured < limit * reference,
                "{mode:?} alias at {alias} Hz: {measured} vs direct {reference}"
            );
        }
    }

    #[test]
    fn halfband_passband_is_flat() {
        // Verify Halfband2x preserves flat passband (< 0.02 dB ripple up to 19 kHz @ 44.1 kHz).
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
            let diff_db = crate::dsp::lin_to_db_f64((out_sq / in_sq).sqrt());
            assert!(
                diff_db.abs() < 0.02,
                "Halfband2x must be flat at {freq_hz} Hz @ 44.1 kHz, got {diff_db:+.4} dB"
            );
        }
    }

    #[test]
    fn zero_drive_keeps_only_the_wet_trim_and_the_current_input_frame() {
        for mode in DriveMode::ALL {
            for mix in [0.0, 0.1, 0.5, 1.0] {
                for output_db in [-6.0, 0.0, 3.0] {
                    let patch = DrivePatch {
                        mode,
                        drive: 0.0,
                        asymmetry: 1.0,
                        tone_hz: DRIVE_MIN_TONE_HZ,
                        output_db,
                        mix,
                    };
                    let mut drive = Drive::new(48_000.0);
                    drive.set_parameters(patch);
                    let mut voice = VoiceDrive::new(
                        crate::rack::DriveModule {
                            mode,
                            drive: 0.0,
                            asymmetry: 1.0,
                            tone_hz: DRIVE_MIN_TONE_HZ,
                            output_db,
                            mix,
                        },
                        48_000.0,
                    );
                    let gain = 1.0 + f64::from(mix) * (db_to_lin_f64(f64::from(output_db)) - 1.0);
                    for input in [[0.17_f32, -0.63], [1.25, -1.0], [0.0, 0.0]] {
                        let expected = input.map(|v| (f64::from(v) * gain) as f32);
                        assert_eq!(drive.process(input, false), expected);
                        assert_eq!(
                            voice
                                .process_stereo(input.map(f64::from), 0.0)
                                .map(|x| x as f32),
                            expected
                        );
                        if output_db == 0.0 {
                            assert_eq!(input.map(|x| drive_transfer_sample(x, &patch)), expected);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn drive_and_mix_crossings_fade_in_both_directions_without_a_stale_attack() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let on = DrivePatch {
                drive: 0.7,
                tone_hz: 1200.0,
                ..DrivePatch::default()
            };
            for off in [
                DrivePatch { drive: 0.0, ..on },
                DrivePatch { mix: 0.0, ..on },
            ] {
                let mut fx = Drive::new(sr);
                fx.set_parameters(off);
                let input = [0.35, -0.35];
                let mut previous = fx.process(input, false);
                assert_eq!(previous, input);
                // A constant signal makes the control transition itself observable.
                for (patch, seconds) in [(on, 0.003), (off, 0.001), (on, 0.1), (off, 0.1)] {
                    fx.set_parameters(patch);
                    for _ in 0..(seconds * sr) as usize {
                        let y = fx.process(input, false);
                        for ch in 0..2 {
                            assert!(
                                (y[ch] - previous[ch]).abs() < 0.025,
                                "sr={sr} {patch:?} {previous:?} -> {y:?}"
                            );
                        }
                        previous = y;
                    }
                    if seconds == 0.1 && patch == on {
                        assert!(previous[0].abs() < 0.01, "{previous:?}");
                    }
                }
                assert_eq!(previous, input);
            }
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

        // Verify HardClip & Fold with non-zero asymmetry generate strong 2nd harmonic on a pure sine
        // (whereas symmetric asymmetry == 0.0 generates negligible H2), while staying DC-free & bounded.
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
            });
            drv.reset();
            let warmup = 4_800;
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
            assert!(
                dc < 2e-3,
                "mode={mode:?} asymmetry=+0.65 must stay DC-blocked: dc={dc}"
            );
        }
    }

    #[test]
    fn soft_knee_guard_is_c1_continuous_transparent_below_knee_and_bounded() {
        // Transparent below knee and odd-symmetric above knee for feedback guard (knee=4, headroom=4).
        for &x in &[-4.0_f64, -2.5, 0.0, 2.5, 4.0] {
            assert_eq!(soft_knee_guard_f64(x, 4.0, 4.0), x);
        }
        for &x in &[-50.0_f64, -8.0, -4.5, 4.5, 8.0, 50.0] {
            let y = soft_knee_guard_f64(x, 4.0, 4.0);
            assert!(
                y.is_finite() && y.abs() > 4.0 && y.abs() <= 8.0,
                "x={x} -> y={y}"
            );
            assert_eq!(y.signum(), x.signum());
            assert!(
                (soft_knee_guard_f64(-x, 4.0, 4.0) + y).abs() < 1e-12,
                "must be odd-symmetric"
            );
        }
        // Check C^1 unit slope across the knee (4.0).
        let eps = 1e-6;
        let slope_left =
            (soft_knee_guard_f64(4.0, 4.0, 4.0) - soft_knee_guard_f64(4.0 - eps, 4.0, 4.0)) / eps;
        let slope_right =
            (soft_knee_guard_f64(4.0 + eps, 4.0, 4.0) - soft_knee_guard_f64(4.0, 4.0, 4.0)) / eps;
        assert!((slope_left - 1.0).abs() < 1e-6);
        assert!((slope_right - 1.0).abs() < 1e-6);

        // Matches voice_guard_f64 exactly at (VOICE_GUARD_KNEE, VOICE_GUARD_HEADROOM).
        for &x in &[-50.0_f64, -8.0, -4.0, -1.0, 0.0, 1.0, 4.0, 8.0, 50.0] {
            assert_eq!(
                voice_guard_f64(x),
                soft_knee_guard_f64(x, VOICE_GUARD_KNEE, VOICE_GUARD_HEADROOM)
            );
        }

        // Non-finite and zero-headroom safety.
        assert_eq!(soft_knee_guard_f64(f64::NAN, 4.0, 4.0), 0.0);
        assert_eq!(soft_knee_guard_f64(f64::INFINITY, 4.0, 4.0), 0.0);
        assert_eq!(soft_knee_guard_f64(10.0, 2.0, 0.0), 2.0);
        assert_eq!(soft_knee_guard_f64(-10.0, 2.0, -1.0), -2.0);
    }

    #[test]
    fn precomputed_shaper_coeffs_match_closed_form_reference_across_all_modes() {
        let ref_soft_clip = |x: f64, drive: f64| -> f64 {
            let x = sanitize_sample_f64(x);
            let d = sanitize_sample_f64(drive).clamp(0.0, 1.0);
            if d <= 0.0 {
                return x;
            }
            let k = d * 5.0;
            let comp = (1.0 + k).powf(-0.22);
            if k < 1e-4 {
                x * comp
            } else {
                (k * x).tanh() / k.tanh() * comp
            }
        };
        let ref_drive = |x: f64, drive: f64, asym: f64, mode: DriveMode| -> f64 {
            let x = sanitize_sample_f64(x);
            let d = sanitize_sample_f64(drive).clamp(0.0, 1.0);
            if d <= 0.0 {
                return x;
            }
            let a = sanitize_sample_f64(asym).clamp(-1.0, 1.0);
            let d2 = d * d;
            let env_a = 1.0 - (-5.0 * d).exp();
            match mode {
                DriveMode::Tape => {
                    let k = d * 1.5 + d2 * 12.5;
                    let bias = 0.08 * d2 + 0.70 * a * env_a;
                    let comp = (1.0 + k).powf(-0.18);
                    if k < 1e-4 {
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
                    let clipped = soft_knee_guard_f64(u_asym, knee, (ceil - knee).max(1e-6));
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
                    let dc = DriveShaperCoeffs::new(d, a, mode);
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
        assert_eq!(
            DriveShaperCoeffs::new(f64::NAN, 0.5, DriveMode::Tape).shape(0.5),
            0.5
        );
    }

    #[test]
    fn subtle_drive_keeps_parallel_levels_even_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for &freq in &[200.0_f64, 1_000.0, 4_000.0, 8_000.0, 12_000.0, 16_000.0] {
                if freq > sr * 0.40 {
                    continue;
                }
                let mut drv = Drive::new(sr);
                drv.set_parameters(DrivePatch {
                    mode: DriveMode::Tape,
                    drive: 0.1,
                    asymmetry: 0.0,
                    tone_hz: DRIVE_MAX_TONE_HZ,
                    output_db: 0.0,
                    mix: 0.5,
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
                let gain_db = crate::dsp::lin_to_db_f64((out_sq / in_sq).sqrt());
                assert!(
                    gain_db > -2.0 && gain_db < 0.2,
                    "sr={sr} freq={freq:.0} Hz: parallel Drive(drive=0.1, mix=0.5) combed to {gain_db:+.2} dB"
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
            };
            drv.set_parameters(nan_patch);
            drv.set_parameters(nan_patch);
            let y = drv.process([0.5, -0.5], false);
            assert!(y[0].is_finite() && y[1].is_finite());

            // drive_transfer_sample defaults NaN mix to DrivePatch::default().mix (1.0).
            let mut wet_ref = DrivePatch {
                mode: DriveMode::Tape,
                drive: 0.75,
                asymmetry: 0.0,
                tone_hz: 12_000.0,
                output_db: 0.0,
                mix: 1.0,
            };
            let ref_y = drive_transfer_sample(0.6, &wet_ref);
            wet_ref.mix = f32::NAN;
            assert_eq!(drive_transfer_sample(0.6, &wet_ref), ref_y);
        }
    }
}
