//! Only distortion takes the oversampled path. The complementary clean
//! component and the dry side of Mix always use the current input frame.
use super::{DriveShaperCoeffs, DRIVE_MAX_TONE_HZ};
use crate::dsp::math::{
    clamp_freq_hz, flush_denormal_f64, lin_to_db_f64, mix_stereo_f64, one_pole_alpha_secs,
    sanitize_clamp_f64, sanitize_sample_f64, sanitize_sample_rate, Smoother, LIN_FLOOR_F64,
    TAIL_SILENCE_FLOOR_F64,
};
use crate::mixer::{DriveMode, DrivePatch};

/// The values heard on this frame, after control smoothing.
pub(super) struct DriveFrame {
    pub(super) drive: f64,
    pub(super) asymmetry: f64,
    pub(super) mode: DriveMode,
    pub(super) gain: f64,
    pub(super) mix: f64,
}

/// A causal four-phase 17-tap decimator. Minimum phase keeps the attack
/// in the current frame. Unity DC gain. Design at a normalized 192 kHz
/// with Remez bands 0–19 and 32–96 kHz, weights 1 and 0.6, then full-length
/// homomorphic minimum phase (65536-point FFT). Each row is one output time.
const FIR: [[f64; 4]; 5] = [
    [
        0.105488169219085,
        0.176684380302254,
        0.249869500084194,
        0.27432350421849,
    ],
    [
        0.231968199935758,
        0.135137058318009,
        0.022093159506287,
        -0.063064314474382,
    ],
    [
        -0.093542869554565,
        -0.072123107232031,
        -0.025227723781916,
        0.015815537407311,
    ],
    [
        0.032657532461168,
        0.026025858916459,
        0.005615994245983,
        -0.032333209602759,
    ],
    [0.010612330030655, 0.0, 0.0, 0.0],
];

#[derive(Clone, Copy, Debug, Default)]
struct Channel {
    last: f64,
    pending: [f64; 4],
}

impl Channel {
    #[inline]
    fn render(&mut self, input: f64, shape: impl Fn(f64) -> f64) -> f64 {
        // Causal quarter intervals, newest first. Convex interpolation
        // preserves the input bounds even at a hard transient.
        let slope = self.last - input;
        self.last = input;
        let phases = [0.0, 0.25, 0.5, 0.75].map(|t| shape(input + t * slope));
        let tap =
            |h: [f64; 4]| h[0] * phases[0] + h[1] * phases[1] + h[2] * phases[2] + h[3] * phases[3];
        let out = self.pending[0] + tap(FIR[0]);
        for i in 0..3 {
            self.pending[i] = self.pending[i + 1] + tap(FIR[i + 1]);
        }
        self.pending[3] = tap(FIR[4]);
        out
    }

    fn quiet(&self) -> bool {
        self.last.abs() < 1e-10 && self.pending.iter().all(|x| x.abs() < 1e-10)
    }
}

/// A single real pole has no transmission zero at Nyquist. This limits
/// phase lag when a parallel signal carries the same high notes.
#[derive(Clone, Copy, Debug)]
struct Tone {
    pole: f64,
    state: [f64; 2],
}

impl Tone {
    fn pole(hz: f64, rate: f64) -> f64 {
        let rate = sanitize_sample_rate(rate);
        let cutoff = clamp_freq_hz(hz, 5.0, rate, f64::from(DRIVE_MAX_TONE_HZ));
        // Solve |H(fc)|² = 1/2, then open the filter continuously over
        // the top octave so the maximum setting is exactly flat.
        let b = 1.0 - (std::f64::consts::TAU * cutoff / rate).cos();
        let pole = 1.0 + b - (b * b + 2.0 * b).sqrt();
        let t = (2.0 * (1.0 - hz / f64::from(DRIVE_MAX_TONE_HZ))).clamp(0.0, 1.0);
        pole * t * t * (3.0 - 2.0 * t)
    }

    #[inline]
    fn process(&mut self, signal: [f64; 2]) -> [f64; 2] {
        for (last, x) in self.state.iter_mut().zip(signal) {
            *last = flush_denormal_f64(x + self.pole * (*last - x));
        }
        self.state
    }

    fn magnitude_db(hz: f64, frequency: f64, rate: f64) -> f64 {
        let p = Self::pole(hz, rate);
        let angle = std::f64::consts::TAU * frequency / sanitize_sample_rate(rate);
        lin_to_db_f64((1.0 - p) / (1.0 + p * p - 2.0 * p * angle.cos()).sqrt())
    }
}

/// Estimate offset in proportion to the contribution reaching the mix.
/// With a varying amount, filtering before scaling can reintroduce DC.
/// This integrator advances by a fixed multiple of the audible contribution
/// and holds its estimate when bipolar modulation crosses zero.
#[derive(Clone, Copy, Debug)]
struct Offset {
    mean: [f64; 2],
    alpha: f64,
}

impl Offset {
    fn new(rate: f64) -> Self {
        // The maximum corner at full strength is 8 Hz. A lighter
        // setting lowers it further. The direct path never enters it.
        const OFFSET_HZ: f64 = 8.0;
        Self {
            mean: [0.0; 2],
            alpha: one_pole_alpha_secs(
                1.0 / sanitize_sample_rate(rate),
                1.0 / (std::f64::consts::TAU * OFFSET_HZ),
            ),
        }
    }

    fn remove(&mut self, mut signal: [f64; 2], weight: f64) -> [f64; 2] {
        for (value, mean) in signal.iter_mut().zip(&mut self.mean) {
            // Let a silent branch drain at full speed even at low Mix.
            let amount = if value.abs() < TAIL_SILENCE_FLOOR_F64 {
                1.0
            } else {
                weight
            };
            *value -= *mean;
            *mean = flush_denormal_f64(*mean + self.alpha * amount * *value);
        }
        signal
    }
}

const MODES: usize = DriveMode::ALL.len();

/// Each mode keeps its share through a retarget. Switching back before
/// a fade finishes starts from the combination actually being heard.
#[derive(Clone, Copy, Debug)]
struct Modes {
    weights: [Smoother; MODES],
    target: Option<DriveMode>,
}

impl Modes {
    fn new(sr: f64) -> Self {
        Self {
            weights: [Smoother::new(0.0, 3.0, sr); MODES],
            target: None,
        }
    }

    #[inline]
    fn advance(&mut self, mode: DriveMode, frames: usize) {
        if self.target == Some(mode) && self.settled() {
            return;
        }
        let first = self.target.is_none();
        if self.target != Some(mode) {
            for (m, w) in DriveMode::ALL.into_iter().zip(&mut self.weights) {
                let share = if m == mode { 1.0 } else { 0.0 };
                if first {
                    w.snap(share);
                } else {
                    w.set_target(share);
                }
            }
            self.target = Some(mode);
        }
        for w in &mut self.weights {
            w.advance_silent(frames);
        }
    }

    fn settled(&self) -> bool {
        self.weights.iter().all(Smoother::is_settled)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct DriveCircuit {
    channels: [Channel; 2],
    offset: Offset,
    modes: Modes,
    tone: Tone,
    tone_hz: f64,
    sample_rate: f64,
    key: (u64, u64, DriveMode),
    shaper: DriveShaperCoeffs,
    active: bool,
    had_cv: bool,
}

impl DriveCircuit {
    pub(super) fn new(sample_rate: f64, tone_hz: f64) -> Self {
        Self {
            channels: Default::default(),
            offset: Offset::new(sample_rate),
            modes: Modes::new(sample_rate),
            tone: Tone {
                pole: Tone::pole(tone_hz, sample_rate),
                state: [0.0; 2],
            },
            tone_hz,
            sample_rate,
            key: (0, 0, DriveMode::Tape),
            shaper: DriveShaperCoeffs::BYPASS,
            active: false,
            had_cv: false,
        }
    }

    pub(super) fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub(super) fn set_tone(&mut self, rate: f64, hz: f64) {
        if rate != self.sample_rate {
            self.offset.alpha = Offset::new(rate).alpha;
            self.modes = Modes::new(rate);
        }
        if rate != self.sample_rate || hz != self.tone_hz {
            self.tone.pole = Tone::pole(hz, rate);
            self.tone_hz = hz;
            self.sample_rate = rate;
        }
    }

    pub(super) fn reset(&mut self) {
        self.modes.target = None;
        self.clear_signal();
    }

    fn clear_signal(&mut self) {
        self.channels = Default::default();
        self.offset.mean = [0.0; 2];
        self.had_cv = false;
        self.tone.state = [0.0; 2];
        self.active = false;
    }

    pub(super) fn quiet(&self) -> bool {
        !self.active
            || self.channels.iter().all(Channel::quiet)
                && self
                    .offset
                    .mean
                    .iter()
                    .all(|v| v.abs() < TAIL_SILENCE_FLOOR_F64)
                && self
                    .tone
                    .state
                    .iter()
                    .all(|x| x.abs() < TAIL_SILENCE_FLOOR_F64)
    }

    pub(super) fn advance_silent(&mut self, mode: DriveMode, frames: usize) {
        self.modes.advance(mode, frames);
    }

    /// Remember the input for interpolation through a CV zero crossing.
    /// Two consecutive silent samples distinguish silence from a single
    /// waveform crossing. Never carry an offset into the next attack.
    fn track_cv_crossing(&mut self, dry: [f64; 2]) {
        if self.active {
            for channel in &mut self.channels {
                channel.pending.fill(0.0);
            }
            self.tone.state = [0.0; 2];
            self.active = false;
        }
        for ((input, channel), mean) in dry
            .into_iter()
            .zip(&mut self.channels)
            .zip(&mut self.offset.mean)
        {
            if input.abs() < TAIL_SILENCE_FLOOR_F64 && channel.last.abs() < TAIL_SILENCE_FLOOR_F64 {
                *mean = 0.0;
            }
            channel.last = input;
        }
    }

    #[inline]
    pub(super) fn process(&mut self, input: [f64; 2], frame: DriveFrame, cv: f64) -> [f64; 2] {
        let dry = input.map(sanitize_sample_f64);
        let drive = sanitize_clamp_f64(frame.drive + cv, 0.0, 1.0, 0.0);
        self.modes.advance(frame.mode, 1);
        let modulated = self.had_cv || cv != 0.0;
        self.had_cv = cv != 0.0;
        if !engaged(drive, frame.mix) {
            // Hold state through a bipolar CV crossing only. A neutral
            // control or fully dry Mix must leave no history to wake up.
            if modulated && frame.mix > LIN_FLOOR_F64 {
                self.track_cv_crossing(dry);
            } else if self.active
                || self.channels.iter().any(|ch| ch.last != 0.0)
                || self.offset.mean != [0.0; 2]
            {
                self.clear_signal();
            }
            return if frame.gain == 1.0 {
                dry
            } else {
                mix_stereo_f64(dry, dry.map(|x| x * frame.gain), frame.mix)
            };
        }
        self.active = true;
        let asym = sanitize_clamp_f64(frame.asymmetry, -1.0, 1.0, 0.0);
        let key = (drive.to_bits(), asym.to_bits(), frame.mode);
        if self.key != key {
            self.key = key;
            self.shaper = DriveShaperCoeffs::new(drive, asym, frame.mode);
        }
        let shaper = self.shaper;
        let (weight, driven) = if self.modes.settled() {
            (shaper.weight, self.render(dry, |x| shaper.driven(x)))
        } else {
            self.render_transition(dry, drive, asym)
        };
        let toned = self.tone.process(driven);
        let corrected = self.offset.remove(toned, weight);
        let wet = mix_stereo_f64(dry, corrected, weight);
        mix_stereo_f64(dry, wet.map(|x| x * frame.gain), frame.mix)
    }

    #[inline]
    fn render(&mut self, dry: [f64; 2], shape: impl Fn(f64) -> f64) -> [f64; 2] {
        let [left, right] = &mut self.channels;
        [left.render(dry[0], &shape), right.render(dry[1], shape)]
    }

    fn render_transition(&mut self, dry: [f64; 2], drive: f64, asym: f64) -> (f64, [f64; 2]) {
        // A mode has both a direct and a driven part. Normalize only
        // the driven parts for the single shared reconstruction filter.
        let mut weight = 0.0;
        let mut parts = [(DriveShaperCoeffs::BYPASS, 0.0); MODES];
        for ((mode, share), part) in DriveMode::ALL
            .into_iter()
            .zip(self.modes.weights)
            .zip(&mut parts)
        {
            if share.current() > 0.0 {
                let curve = DriveShaperCoeffs::new(drive, asym, mode);
                let amount = share.current() * curve.weight;
                weight += amount;
                *part = (curve, amount);
            }
        }
        let driven = self.render(dry, |x| {
            parts
                .iter()
                .map(|(curve, amount)| curve.driven(x) * amount)
                .sum::<f64>()
                / weight
        });
        (weight, driven)
    }
}

fn engaged(drive: f64, mix: f64) -> bool {
    drive > LIN_FLOOR_F64 && mix > LIN_FLOOR_F64
}

impl DrivePatch {
    pub(super) fn driven(&self) -> bool {
        engaged(f64::from(self.drive), f64::from(self.wet_mix()))
    }

    /// Snap the destination before smoothing so a fade toward the dry
    /// endpoint can actually reach it from above.
    #[inline]
    pub(super) fn wet_mix(&self) -> f32 {
        let (lo, hi) = crate::mixer::EffectParam::Mix.range();
        let mix = crate::dsp::math::sanitize_clamp_f32(self.mix, lo, hi, Self::default().mix);
        if mix <= crate::dsp::math::LIN_FLOOR_F32 {
            0.0
        } else {
            mix
        }
    }

    /// Whether the driven signal passes through an audible Tone filter.
    pub fn tone_active(&self) -> bool {
        self.driven() && self.tone_hz < DRIVE_MAX_TONE_HZ
    }

    /// Steady response of Tone on the driven component, for the effect editor.
    pub fn tone_response_db(&self, frequency: f64, sample_rate: f64) -> f64 {
        if !self.tone_active() {
            return 0.0;
        }
        Tone::magnitude_db(f64::from(self.tone_hz), frequency, sample_rate)
    }
}
