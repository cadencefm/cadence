//! Exponential ADSR voice envelopes, UI ADSR curve evaluation, and sample-accurate
//! rhythmic step envelopes.

use crate::bounds;
use crate::fade::{CHOKE_MS, TAIL_SILENCE_FLOOR};
use crate::finite::{sanitize_at_least, sanitize_clamp};
use crate::rate::sanitize_sample_rate;
use crate::smooth::{
    self, decay_coeff_60db_ms, one_pole_coeff_ms, one_pole_decay_ms, DECAY_LN_60DB,
};
use crate::tempo::Bpm;

modes! {
    /// Whether an envelope follows its gate or runs to completion from one trigger.
    #[derive(Default)]
    pub enum TriggerMode {
        #[default]
        Gate,
        OneShot,
    }
}

pub const MAX_FILTER_ENV_STEPS: usize = 64;

/// Fixed-size zero-allocation trigger grid consumed on the real-time audio thread
/// (either copied from an external groove bank snapshot or compiled from any project `Pattern`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledFilterPattern {
    /// Steps per 4/4 bar (`8`, `16`, or `32`).
    pub resolution: u8,
    /// Active step count (`1..=64`).
    pub length: u8,
    /// Smooth sweep slew vs. snappy trigger attack.
    pub smooth_attack: bool,
    /// Velocity slots (`0` = rest/decay, `1..=127` = trigger level).
    pub steps: [u8; MAX_FILTER_ENV_STEPS],
}

impl Default for CompiledFilterPattern {
    fn default() -> Self {
        Self::neutral()
    }
}

impl CompiledFilterPattern {
    /// Neutral 1-step pulse fallback (zero external files, zero allocations).
    pub const fn neutral() -> Self {
        let mut steps = [0u8; MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        Self {
            resolution: 16,
            length: 1,
            smooth_attack: false,
            steps,
        }
    }

    /// Resolve a groove (`0..=127`) from an explicit compiled groove bank slice,
    /// falling back gracefully to [`Self::neutral`] when absent.
    pub fn from_bank(bank: &[CompiledFilterPattern], id: u8) -> Self {
        bank.get(usize::from(id))
            .copied()
            .unwrap_or_else(Self::neutral)
    }

    /// Number of pattern steps per 16th-note transport step (`0.5`, `1.0`, or `2.0`).
    #[inline]
    pub fn steps_per_sixteenth(self) -> f64 {
        match self.resolution {
            8 => 0.5,
            32 => 2.0,
            _ => 1.0,
        }
    }

    /// Active slice of step velocities (`len == self.length`).
    #[inline]
    pub fn active_steps(&self) -> &[u8] {
        let len = usize::from(self.length).clamp(1, MAX_FILTER_ENV_STEPS);
        self.steps.get(..len).unwrap_or(&self.steps)
    }

    /// Resolve absolute pattern step, wrapped slot index, and trigger velocity (`0..=127`)
    /// at fractional 16th-note song position `song_step_16th`.
    #[inline]
    pub fn step_at(&self, song_step_16th: f64) -> (u64, usize, u8) {
        let len = usize::from(self.length).clamp(1, MAX_FILTER_ENV_STEPS);
        let pos = sanitize_at_least(song_step_16th, 0.0);
        let pat_pos = (pos * self.steps_per_sixteenth()).floor() as u64;
        let slot = (pat_pos % len as u64) as usize;
        (pat_pos, slot, self.steps.get(slot).copied().unwrap_or(0))
    }

    /// Lightweight deterministic preview of `(active_slot, env_level_0_to_1)` at `song_step_16th`
    /// for UI visualizers so the GPU Filter Deck matches the real-time DSP sweep exactly.
    pub fn preview_envelope(&self, song_step_16th: f64, bpm: Bpm, decay_ms: f32) -> (usize, f32) {
        crate::env::RhythmicEnv::eval_at(self, song_step_16th, bpm, decay_ms)
    }
}

/// A time an envelope takes, in milliseconds, held to no less than `shortest`: one past
/// either end is that end, so an endless one is the longest there is, and one that is
/// not a number is `shortest`.
#[inline]
fn held_ms(ms: f32, shortest: f32) -> f32 {
    sanitize_clamp(ms, shortest, f32::MAX, shortest)
}

/// Stage of an [`AdsrState`] envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdsrStage {
    Attack,
    Decay,
    Sustain,
    Release,
    Done,
}

/// Zero-allocation exponential ADSR envelope supporting `TriggerMode::OneShot`,
/// click-free retriggering, legato progress adoption, and 3.5 ms drum-kit chokes.
#[derive(Clone, Copy, Debug)]
pub struct AdsrState {
    stage: AdsrStage,
    level: f64,
    remaining: u64,
    attack_frames: u64,
    decay_frames: u64,
    release_frames: u64,
    decay_coeff: f64,
    release_coeff: f64,
    one_shot: bool,
}

impl AdsrState {
    /// The shortest time a stage takes, in milliseconds: the shortest a decay takes.
    const SHORTEST_MS: f32 = smooth::SHORTEST_DECAY_MS as f32;

    fn ms_to_frames(sr: f64, ms: f32) -> u64 {
        let held = held_ms(ms, Self::SHORTEST_MS);
        (f64::from(held) * 0.001 * sr).round().max(1.0) as u64
    }

    /// Create a freshly triggered envelope starting from `level = 0.0`.
    pub fn new(
        sample_rate: f64,
        attack_ms: f32,
        decay_ms: f32,
        release_ms: f32,
        trigger_mode: TriggerMode,
    ) -> Self {
        Self::new_with_one_shot(
            sample_rate,
            attack_ms,
            decay_ms,
            release_ms,
            trigger_mode == TriggerMode::OneShot,
        )
    }

    /// Create a freshly triggered envelope with explicit `one_shot` flag.
    pub fn new_with_one_shot(
        sample_rate: f64,
        attack_ms: f32,
        decay_ms: f32,
        release_ms: f32,
        one_shot: bool,
    ) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let attack_frames = Self::ms_to_frames(sr, attack_ms);
        let decay_frames = Self::ms_to_frames(sr, decay_ms);
        let release_frames = Self::ms_to_frames(sr, release_ms);
        Self {
            stage: AdsrStage::Attack,
            level: 0.0,
            remaining: attack_frames,
            attack_frames,
            decay_frames,
            release_frames,
            decay_coeff: decay_coeff_60db_ms(f64::from(decay_ms), sr),
            release_coeff: decay_coeff_60db_ms(f64::from(release_ms), sr),
            one_shot,
        }
    }

    /// Zero-click retrigger: enters `Attack` from the current `level` without
    /// resetting `level` to `0.0` (eliminates non-legato mono retrigger pops).
    pub fn retrigger(
        &mut self,
        sample_rate: f64,
        attack_ms: f32,
        decay_ms: f32,
        release_ms: f32,
        trigger_mode: TriggerMode,
    ) {
        let prev_level = self.level.clamp(0.0, 1.0);
        *self = Self::new(sample_rate, attack_ms, decay_ms, release_ms, trigger_mode);
        self.level = prev_level;
    }

    /// Enter the `Release` stage (no-op if already releasing or done).
    #[inline]
    pub fn release(&mut self) {
        if !matches!(self.stage, AdsrStage::Release | AdsrStage::Done) {
            self.stage = AdsrStage::Release;
            self.remaining = self.release_frames;
        }
    }

    /// Fast ~3.5 ms choke fade for drum-kit choke groups.
    #[inline]
    pub fn choke(&mut self, sample_rate: f64) {
        if self.stage != AdsrStage::Done {
            let sr = sanitize_sample_rate(sample_rate);
            let frames = (CHOKE_MS * 0.001 * sr).round().max(1.0) as u64;
            self.stage = AdsrStage::Release;
            self.release_frames = frames;
            self.release_coeff = decay_coeff_60db_ms(CHOKE_MS, sr);
            self.remaining = frames;
        }
    }

    /// Legato progress transfer: preserves audible stage/level while adopting the
    /// new trigger's timing for the remainder of the stage and subsequent stages.
    pub fn adopt_progress_from(&mut self, previous: Self) {
        self.stage = previous.stage;
        self.level = previous.level;
        let (prev_dur, dur) = match self.stage {
            AdsrStage::Attack => (previous.attack_frames, self.attack_frames),
            AdsrStage::Decay => (previous.decay_frames, self.decay_frames),
            AdsrStage::Release => (previous.release_frames, self.release_frames),
            AdsrStage::Sustain | AdsrStage::Done => {
                self.remaining = 0;
                return;
            }
        };
        let frac = previous.remaining as f64 / prev_dur.max(1) as f64;
        self.remaining = (frac * dur as f64).round().max(1.0) as u64;
    }

    /// Advance by one sample and return the envelope level in `[0.0, 1.0]`.
    #[inline]
    pub fn next(&mut self, sustain: f32) -> f64 {
        let sustain = if self.one_shot {
            0.0
        } else {
            f64::from(crate::finite::sanitize_unit(sustain))
        };
        match self.stage {
            AdsrStage::Attack => {
                self.level += (1.0 - self.level) / self.remaining.max(1) as f64;
                self.remaining = self.remaining.saturating_sub(1);
                if self.remaining == 0 {
                    self.level = 1.0;
                    self.stage = AdsrStage::Decay;
                    self.remaining = self.decay_frames;
                }
            }
            AdsrStage::Decay => {
                self.level = sustain + (self.level - sustain) * self.decay_coeff;
                self.remaining = self.remaining.saturating_sub(1);
                if self.remaining == 0 {
                    self.level = sustain;
                    self.stage = if self.one_shot {
                        AdsrStage::Done
                    } else {
                        AdsrStage::Sustain
                    };
                }
            }
            AdsrStage::Sustain => self.level = sustain,
            AdsrStage::Release => {
                self.level *= self.release_coeff;
                self.remaining = self.remaining.saturating_sub(1);
                if self.remaining == 0 || self.level < TAIL_SILENCE_FLOOR {
                    self.level = 0.0;
                    self.stage = AdsrStage::Done;
                }
            }
            AdsrStage::Done => self.level = 0.0,
        }
        self.level
    }

    #[inline]
    pub fn level(&self) -> f64 {
        self.level
    }

    #[inline]
    pub fn stage(&self) -> AdsrStage {
        self.stage
    }

    #[inline]
    pub fn is_done(&self) -> bool {
        self.stage == AdsrStage::Done
    }

    #[inline]
    pub fn is_releasing(&self) -> bool {
        matches!(self.stage, AdsrStage::Release | AdsrStage::Done)
    }
}

/// Zero-allocation hold + `-60 dB` exponential decay envelope (`1.0 -> 0.0`),
/// used for transient pitch sweeps (e.g. analog kick/tom capacitor hold + discharge).
#[derive(Clone, Copy, Debug)]
pub struct HoldDecayEnv {
    level: f64,
    hold_frames: u32,
    decay_coeff: f64,
}

impl HoldDecayEnv {
    /// The longest it holds, in milliseconds.
    const LONGEST_HOLD_MS: f32 = 5_000.0;
    /// The shortest it decays in, in milliseconds.
    const SHORTEST_DECAY_MS: f32 = 1.0;

    /// Create a freshly triggered envelope at `1.0`, holding for `hold_ms` ms
    /// before decaying exponentially (`-60 dB` in `decay_ms` ms). A hold past its
    /// longest is its longest, and an endless decay never falls; a hold that is not a
    /// number is none, and a decay that is not a number the shortest.
    pub fn new(sample_rate: f64, hold_ms: f32, decay_ms: f32) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let hold = sanitize_clamp(hold_ms, 0.0, Self::LONGEST_HOLD_MS, 0.0);
        let decay = held_ms(decay_ms, Self::SHORTEST_DECAY_MS);
        let hold_frames = (f64::from(hold) * 0.001 * sr)
            .round()
            .clamp(0.0, u32::MAX as f64) as u32;
        let decay_coeff = decay_coeff_60db_ms(f64::from(decay), sr);
        Self {
            level: 1.0,
            hold_frames,
            decay_coeff,
        }
    }

    /// Read the current level (`1.0` on sample 0) and advance by one sample frame.
    #[inline]
    pub fn next_sample(&mut self) -> f64 {
        let out = self.level;
        if self.hold_frames > 0 {
            self.hold_frames -= 1;
        } else {
            self.level *= self.decay_coeff;
            if self.level < TAIL_SILENCE_FLOOR {
                self.level = 0.0;
            }
        }
        out
    }

    /// Current envelope level without advancing.
    #[inline]
    pub fn level(&self) -> f64 {
        self.level
    }
}

/// Evaluate a visual ADSR curve with true exponential decay & release (`-60 dB`)
/// and full `TriggerMode::OneShot` support.
///
/// Returns `samples` `(x, y)` points with `x ∈ [0.0, 1.0]` and `y ∈ [0.0, 1.0]`.
pub fn eval_adsr_curve(
    attack_ms: f32,
    decay_ms: f32,
    sustain: f32,
    release_ms: f32,
    one_shot: bool,
    samples: usize,
) -> Vec<(f32, f32)> {
    let n = samples.max(6);
    let seg = |ms: f32| (held_ms(ms, 0.5) + 1.0).ln() / 9.0;
    let a = seg(attack_ms).clamp(0.03, 0.30);
    let d = seg(decay_ms).clamp(0.05, 0.30);
    let s = if one_shot || !sustain.is_finite() {
        0.0
    } else {
        sustain.clamp(0.0, 1.0)
    };

    let mut out = Vec::with_capacity(n);
    if one_shot {
        let total = a + d;
        let t_a = a / total;
        // Allocate points cleanly so the exact peak at (t_a, 1.0) is always represented.
        let atk_pts = ((n as f32 * t_a).round() as usize).clamp(2, n - 3);
        let dec_pts = n - atk_pts;
        for i in 0..atk_pts {
            let u = i as f32 / (atk_pts - 1) as f32;
            out.push((u * t_a, u));
        }
        for j in 1..=dec_pts {
            let u = j as f32 / dec_pts as f32;
            let x = t_a + u * (1.0 - t_a);
            let y = if j == dec_pts {
                0.0
            } else {
                (-DECAY_LN_60DB * f64::from(u)).exp() as f32
            };
            out.push((x, y));
        }
        return out;
    }

    let r = seg(release_ms).clamp(0.05, 0.30);
    let hold = (1.0 - a - d - r).max(0.14);
    let total = a + d + hold + r;
    let t_a = a / total;
    let t_d = (a + d) / total;
    let t_h = (a + d + hold) / total;

    // Distribute interior samples while guaranteeing exact breakpoints (0, t_a, t_d, t_h, 1).
    let rem = n - 5;
    let d_extra = ((rem as f32) * 0.45).round() as usize;
    let r_extra = ((rem as f32) * 0.45).round() as usize;
    let a_extra = rem.saturating_sub(d_extra + r_extra);

    // Attack: 0 ..= t_a
    let a_steps = a_extra + 1;
    for i in 0..=a_steps {
        let u = i as f32 / a_steps as f32;
        out.push((u * t_a, u));
    }
    // Decay: (t_a ..= t_d) with exact exponential decay from 1.0 to sustain
    let d_steps = d_extra + 1;
    for i in 1..=d_steps {
        let u = i as f32 / d_steps as f32;
        let x = t_a + u * (t_d - t_a);
        let y = if i == d_steps {
            s
        } else {
            s + (1.0 - s) * (-DECAY_LN_60DB * f64::from(u)).exp() as f32
        };
        out.push((x, y));
    }
    // Sustain hold end point
    out.push((t_h, s));
    // Release: (t_h ..= 1.0) with exact exponential release from sustain to 0.0
    let r_steps = r_extra + 1;
    for i in 1..=r_steps {
        let u = i as f32 / r_steps as f32;
        let x = t_h + u * (1.0 - t_h);
        let y = if i == r_steps {
            0.0
        } else {
            s * (-DECAY_LN_60DB * f64::from(u)).exp() as f32
        };
        out.push((x, y));
    }
    out
}

modes! {
    /// The contour a modular envelope follows.
    #[derive(Default)]
    pub enum EnvMode {
        #[default]
        Adsr,
        HoldDecay,
    }
}

/// Pure DSP parameter snapshot shared by [`ModularEnv`] and [`eval_modular_env_curve`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModularEnvParams {
    pub mode: EnvMode,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub decay_ms: f32,
    pub sustain: f32,
    pub release_ms: f32,
    pub trigger_mode: TriggerMode,
    pub delay_ms: f32,
    pub bursts: u8,
    pub burst_spacing_ms: f32,
}

impl Default for ModularEnvParams {
    fn default() -> Self {
        Self {
            mode: EnvMode::Adsr,
            attack_ms: 4.0,
            hold_ms: 0.0,
            decay_ms: 250.0,
            sustain: 0.7,
            release_ms: 180.0,
            trigger_mode: TriggerMode::Gate,
            delay_ms: 0.0,
            bursts: 1,
            burst_spacing_ms: 10.0,
        }
    }
}

impl ModularEnvParams {
    #[inline]
    fn sanitized(self) -> Self {
        Self {
            mode: self.mode,
            attack_ms: sanitize_clamp(self.attack_ms, 0.1, 10_000.0, 4.0),
            hold_ms: sanitize_clamp(self.hold_ms, 0.0, 500.0, 0.0),
            decay_ms: sanitize_clamp(self.decay_ms, 1.0, 20_000.0, 250.0),
            sustain: sanitize_clamp(self.sustain, 0.0, 1.0, 0.7),
            release_ms: sanitize_clamp(self.release_ms, 1.0, 20_000.0, 180.0),
            trigger_mode: self.trigger_mode,
            delay_ms: sanitize_clamp(self.delay_ms, 0.0, 500.0, 0.0),
            bursts: self.bursts.clamp(1, 8),
            burst_spacing_ms: sanitize_clamp(self.burst_spacing_ms, 2.0, 50.0, 10.0),
        }
    }
}

/// Zero-allocation modular envelope composing [`AdsrState`] and [`HoldDecayEnv`] with
/// optional trigger pre-delay (`0..=500 ms`), multi-burst retriggering (`1..=8` bursts
/// spaced `2..=50 ms`, e.g., authentic TR-909 handclap & flam contours), click-free
/// retriggering, legato progress adoption, and 3.5 ms drum-kit chokes.
#[derive(Clone, Copy, Debug)]
pub struct ModularEnv {
    sample_rate: f64,
    params: ModularEnvParams,
    adsr: AdsrState,
    hold_decay: HoldDecayEnv,
    hd_level: f64,
    hd_release_coeff: f64,
    hd_releasing: bool,
    hd_done: bool,
    delay_remaining: u64,
    bursts_left: u8,
    burst_spacing_frames: u64,
    burst_countdown: u64,
    started: bool,
    level: f64,
}

impl ModularEnv {
    /// How many frames a time its settings hold takes.
    #[inline]
    fn ms_to_frames(sr: f64, ms: f32) -> u64 {
        (f64::from(ms) * 0.001 * sr).round() as u64
    }

    /// Create a freshly triggered [`ModularEnv`].
    pub fn new(sample_rate: f64, params: ModularEnvParams) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let p = params.sanitized();
        let delay_remaining = Self::ms_to_frames(sr, p.delay_ms);
        let burst_spacing_frames = Self::ms_to_frames(sr, p.burst_spacing_ms).max(1);
        let bursts_left = p.bursts.saturating_sub(1);
        let mut env = Self {
            sample_rate: sr,
            params: p,
            adsr: AdsrState::new(sr, p.attack_ms, p.decay_ms, p.release_ms, p.trigger_mode),
            hold_decay: HoldDecayEnv::new(sr, p.hold_ms, p.decay_ms),
            hd_level: 0.0,
            hd_release_coeff: decay_coeff_60db_ms(f64::from(p.release_ms), sr),
            hd_releasing: false,
            hd_done: true,
            delay_remaining,
            bursts_left,
            burst_spacing_frames,
            burst_countdown: 0,
            started: false,
            level: 0.0,
        };
        if delay_remaining == 0 {
            env.fire_burst(false);
        }
        env
    }

    /// Create an idle (silent, `is_done() == true`) [`ModularEnv`], useful for
    /// envelopes driven strictly by an external `TrigIn` cable.
    pub fn new_idle(sample_rate: f64, params: ModularEnvParams) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let p = params.sanitized();
        let mut adsr = AdsrState::new(sr, p.attack_ms, p.decay_ms, p.release_ms, p.trigger_mode);
        adsr.stage = AdsrStage::Done;
        adsr.level = 0.0;
        adsr.remaining = 0;
        Self {
            sample_rate: sr,
            params: p,
            adsr,
            hold_decay: HoldDecayEnv::new(sr, 0.0, 1.0),
            hd_level: 0.0,
            hd_release_coeff: decay_coeff_60db_ms(f64::from(p.release_ms), sr),
            hd_releasing: false,
            hd_done: true,
            delay_remaining: 0,
            bursts_left: 0,
            burst_spacing_frames: Self::ms_to_frames(sr, p.burst_spacing_ms).max(1),
            burst_countdown: 0,
            started: true,
            level: 0.0,
        }
    }

    fn fire_burst(&mut self, carry_level: bool) {
        self.started = true;
        let is_pre_burst = self.bursts_left > 0;
        let p = self.params;
        match p.mode {
            EnvMode::Adsr => {
                let prev = if carry_level {
                    self.level.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if is_pre_burst {
                    let atk = p.attack_ms.min(p.burst_spacing_ms * 0.25).max(0.1);
                    let dec = p.decay_ms.min(p.burst_spacing_ms * 1.15).max(1.0);
                    self.adsr = AdsrState::new_with_one_shot(
                        self.sample_rate,
                        atk,
                        dec,
                        p.release_ms,
                        true,
                    );
                    self.burst_countdown = self.burst_spacing_frames;
                } else {
                    self.adsr = AdsrState::new(
                        self.sample_rate,
                        p.attack_ms,
                        p.decay_ms,
                        p.release_ms,
                        p.trigger_mode,
                    );
                    self.burst_countdown = 0;
                }
                self.adsr.level = prev;
                self.level = prev;
            }
            EnvMode::HoldDecay => {
                if is_pre_burst {
                    let hold = p.hold_ms.min(p.burst_spacing_ms * 0.25);
                    let dec = p.decay_ms.min(p.burst_spacing_ms * 1.15).max(1.0);
                    self.hold_decay = HoldDecayEnv::new(self.sample_rate, hold, dec);
                    self.burst_countdown = self.burst_spacing_frames;
                } else {
                    self.hold_decay = HoldDecayEnv::new(self.sample_rate, p.hold_ms, p.decay_ms);
                    self.burst_countdown = 0;
                }
                self.hd_level = 1.0;
                self.hd_release_coeff =
                    decay_coeff_60db_ms(f64::from(p.release_ms), self.sample_rate);
                self.hd_releasing = false;
                self.hd_done = false;
                self.level = 1.0;
            }
        }
    }

    /// Zero-click retrigger preserving the current level in `Adsr` mode and
    /// arming any configured pre-delay and burst sequence.
    pub fn retrigger(&mut self, sample_rate: f64, params: ModularEnvParams) {
        let prev_level = self.level.clamp(0.0, 1.0);
        let sr = sanitize_sample_rate(sample_rate);
        let p = params.sanitized();
        self.sample_rate = sr;
        self.params = p;
        self.delay_remaining = Self::ms_to_frames(sr, p.delay_ms);
        self.burst_spacing_frames = Self::ms_to_frames(sr, p.burst_spacing_ms).max(1);
        self.bursts_left = p.bursts.saturating_sub(1);
        self.burst_countdown = 0;
        self.hd_release_coeff = decay_coeff_60db_ms(f64::from(p.release_ms), sr);
        self.hd_releasing = false;
        self.level = prev_level;
        if self.delay_remaining == 0 {
            self.fire_burst(true);
        } else {
            self.started = false;
            self.hd_done = false;
        }
    }

    /// Enter release on note-off. Honored in `TriggerMode::Gate`; ignored for `OneShot`.
    #[inline]
    pub fn release(&mut self) {
        if self.params.trigger_mode == TriggerMode::OneShot {
            return;
        }
        if !self.started {
            // Released before pre-delay expired: cancel pending burst cleanly.
            // If an active pre-retrigger tail is still decaying, release it smoothly
            // from its current level instead of dropping to 0.0 with a click.
            self.delay_remaining = 0;
            self.bursts_left = 0;
            self.burst_countdown = 0;
            self.started = true;
            if self.level < TAIL_SILENCE_FLOOR {
                self.level = 0.0;
                self.adsr.stage = AdsrStage::Done;
                self.adsr.level = 0.0;
                self.hd_level = 0.0;
                self.hd_done = true;
            } else {
                match self.params.mode {
                    EnvMode::Adsr => {
                        self.adsr = AdsrState::new(
                            self.sample_rate,
                            self.params.attack_ms,
                            self.params.decay_ms,
                            self.params.release_ms,
                            self.params.trigger_mode,
                        );
                        self.adsr.level = self.level;
                        self.adsr.release();
                    }
                    EnvMode::HoldDecay => {
                        self.hd_level = self.level;
                        self.hd_releasing = true;
                        self.hd_done = false;
                    }
                }
            }
            return;
        }
        self.bursts_left = 0;
        self.burst_countdown = 0;
        match self.params.mode {
            EnvMode::Adsr => self.adsr.release(),
            EnvMode::HoldDecay => {
                if !self.hd_done {
                    self.hd_releasing = true;
                }
            }
        }
    }

    /// Fast ~3.5 ms choke fade for drum-kit choke groups. Cancels pending delay and bursts.
    #[inline]
    pub fn choke(&mut self, sample_rate: f64) {
        let sr = sanitize_sample_rate(sample_rate);
        self.delay_remaining = 0;
        self.bursts_left = 0;
        self.burst_countdown = 0;
        if !self.started {
            self.started = true;
            if self.level < TAIL_SILENCE_FLOOR {
                self.level = 0.0;
                self.adsr.stage = AdsrStage::Done;
                self.adsr.level = 0.0;
                self.hd_level = 0.0;
                self.hd_done = true;
            } else {
                match self.params.mode {
                    EnvMode::Adsr => {
                        self.adsr.level = self.level;
                        self.adsr.stage = AdsrStage::Attack;
                        self.adsr.choke(sr);
                    }
                    EnvMode::HoldDecay => {
                        self.hd_level = self.level;
                        self.hd_release_coeff = decay_coeff_60db_ms(CHOKE_MS, sr);
                        self.hd_releasing = true;
                        self.hd_done = false;
                    }
                }
            }
            return;
        }
        match self.params.mode {
            EnvMode::Adsr => self.adsr.choke(sr),
            EnvMode::HoldDecay => {
                if !self.hd_done {
                    self.hd_release_coeff = decay_coeff_60db_ms(CHOKE_MS, sr);
                    self.hd_releasing = true;
                }
            }
        }
    }

    /// Legato progress transfer from a previously active mono voice, including
    /// seamless cross-mode transitions (`Adsr <-> HoldDecay`).
    pub fn adopt_progress_from(&mut self, previous: Self) {
        self.started = previous.started;
        self.delay_remaining = previous.delay_remaining;
        self.bursts_left = previous.bursts_left;
        self.burst_countdown = previous.burst_countdown;
        let prev_level = previous.level.clamp(0.0, 1.0);
        self.level = prev_level;
        match (previous.params.mode, self.params.mode) {
            (EnvMode::Adsr, EnvMode::Adsr) => self.adsr.adopt_progress_from(previous.adsr),
            (EnvMode::HoldDecay, EnvMode::HoldDecay) => {
                self.hold_decay = previous.hold_decay;
                self.hd_level = previous.hd_level;
                self.hd_releasing = previous.hd_releasing;
                self.hd_done = previous.hd_done;
            }
            (EnvMode::HoldDecay, EnvMode::Adsr) => {
                if !previous.started {
                    self.adsr.level = prev_level;
                } else if previous.hd_done || prev_level < TAIL_SILENCE_FLOOR {
                    self.adsr.stage = AdsrStage::Done;
                    self.adsr.level = 0.0;
                    self.adsr.remaining = 0;
                    self.level = 0.0;
                } else if previous.hd_releasing {
                    self.adsr.stage = AdsrStage::Release;
                    self.adsr.level = prev_level;
                    self.adsr.remaining = self.adsr.release_frames;
                } else {
                    self.adsr.stage = AdsrStage::Decay;
                    self.adsr.level = prev_level;
                    self.adsr.remaining = self.adsr.decay_frames;
                }
            }
            (EnvMode::Adsr, EnvMode::HoldDecay) => {
                if !previous.started {
                    self.hd_level = prev_level;
                    self.hd_releasing = false;
                    self.hd_done = false;
                } else if previous.adsr.is_done() || prev_level < TAIL_SILENCE_FLOOR {
                    self.hd_level = 0.0;
                    self.hd_releasing = false;
                    self.hd_done = true;
                    self.level = 0.0;
                } else if previous.adsr.is_releasing() {
                    self.hd_level = prev_level;
                    self.hd_releasing = true;
                    self.hd_done = false;
                } else {
                    let mut hd = HoldDecayEnv::new(self.sample_rate, 0.0, self.params.decay_ms);
                    hd.level = prev_level;
                    self.hold_decay = hd;
                    self.hd_level = prev_level;
                    self.hd_releasing = false;
                    self.hd_done = false;
                }
            }
        }
    }

    /// Advance by one sample and return the envelope level in `[0.0, 1.0]`.
    #[inline]
    pub fn next(&mut self, sustain: f32) -> f64 {
        if !self.started {
            if self.delay_remaining > 0 {
                self.delay_remaining -= 1;
                if self.level > 0.0 {
                    self.level *= self.hd_release_coeff;
                    if self.level < TAIL_SILENCE_FLOOR {
                        self.level = 0.0;
                    }
                }
                return self.level;
            }
            self.fire_burst(self.level > 0.0);
        }

        let is_pre_burst = self.bursts_left > 0;
        let val = match self.params.mode {
            EnvMode::Adsr => {
                let s = if is_pre_burst { 0.0 } else { sustain };
                self.adsr.next(s)
            }
            EnvMode::HoldDecay => {
                if self.hd_done {
                    0.0
                } else if self.hd_releasing {
                    let out = self.hd_level;
                    self.hd_level *= self.hd_release_coeff;
                    if self.hd_level < TAIL_SILENCE_FLOOR {
                        self.hd_level = 0.0;
                        self.hd_done = true;
                    }
                    out
                } else {
                    let out = self.hold_decay.next_sample();
                    self.hd_level = self.hold_decay.level();
                    if self.hd_level < TAIL_SILENCE_FLOOR {
                        self.hd_level = 0.0;
                        self.hd_done = true;
                    }
                    out
                }
            }
        };
        self.level = val;

        if self.bursts_left > 0 {
            self.burst_countdown = self.burst_countdown.saturating_sub(1);
            if self.burst_countdown == 0 {
                self.bursts_left -= 1;
                self.fire_burst(true);
            }
        }
        val
    }

    #[inline]
    pub fn level(&self) -> f64 {
        self.level
    }

    #[inline]
    pub fn stage(&self) -> AdsrStage {
        if !self.started {
            return AdsrStage::Attack;
        }
        match self.params.mode {
            EnvMode::Adsr => self.adsr.stage(),
            EnvMode::HoldDecay => {
                if self.hd_done {
                    AdsrStage::Done
                } else if self.hd_releasing {
                    AdsrStage::Release
                } else {
                    AdsrStage::Decay
                }
            }
        }
    }

    #[inline]
    pub fn is_done(&self) -> bool {
        if !self.started || self.bursts_left > 0 {
            return false;
        }
        match self.params.mode {
            EnvMode::Adsr => self.adsr.is_done(),
            EnvMode::HoldDecay => self.hd_done,
        }
    }

    #[inline]
    pub fn is_releasing(&self) -> bool {
        if !self.started || self.bursts_left > 0 {
            return false;
        }
        match self.params.mode {
            EnvMode::Adsr => self.adsr.is_releasing(),
            EnvMode::HoldDecay => self.hd_releasing || self.hd_done,
        }
    }
}

/// Evaluate a visual [`ModularEnv`] contour across `samples` `(x, y)` points
/// (`x ∈ [0.0, 1.0]`, `y ∈ [0.0, 1.0]`), sharing exact exponential `-60 dB` decay,
/// pre-delay, multi-burst spikes, and `EnvMode::{Adsr, HoldDecay}` semantics.
pub fn eval_modular_env_curve(params: ModularEnvParams, samples: usize) -> Vec<(f32, f32)> {
    let p = params.sanitized();
    let n = samples.max(8);
    let one_shot = p.trigger_mode == TriggerMode::OneShot;

    if p.mode == EnvMode::Adsr && p.delay_ms <= 0.01 && p.bursts <= 1 {
        return eval_adsr_curve(
            p.attack_ms,
            p.decay_ms,
            p.sustain,
            p.release_ms,
            one_shot,
            n,
        );
    }

    // Build exact piecewise breakpoints on an internal [0.0, 1.0] timeline, then
    // sample cleanly at exact peaks and uniform interior coordinates so every
    // pre-delay, burst peak, hold plateau, and exponential tail stays sharp.
    let seg = |ms: f32| (ms.max(0.5) + 1.0).ln() / 9.0;
    let w_delay = if p.delay_ms > 0.01 {
        seg(p.delay_ms).clamp(0.05, 0.22)
    } else {
        0.0
    };
    let pre_bursts = usize::from(p.bursts.saturating_sub(1));
    let burst_unit = if pre_bursts > 0 {
        (0.38 / pre_bursts as f32).clamp(0.035, 0.14)
    } else {
        0.0
    };
    let w_bursts = burst_unit * pre_bursts as f32;
    let w_tail = (1.0 - w_delay - w_bursts).max(0.32);
    let total = w_delay + w_bursts + w_tail;

    let x_delay_end = w_delay / total;
    let burst_w = burst_unit / total;
    let tail_start = (w_delay + w_bursts) / total;
    let tail_w = w_tail / total;

    // Helper evaluating the tail shape for u in [0.0, 1.0].
    let eval_tail = |u: f32| -> f32 {
        let u = u.clamp(0.0, 1.0);
        match p.mode {
            EnvMode::HoldDecay => {
                let w_h = if p.hold_ms > 0.01 {
                    seg(p.hold_ms).clamp(0.04, 0.35)
                } else {
                    0.0
                };
                let w_d = seg(p.decay_ms).clamp(0.15, 0.85);
                let h_end = w_h / (w_h + w_d);
                if u <= h_end {
                    1.0
                } else if u >= 1.0 - 1e-6 {
                    0.0
                } else {
                    let du = (u - h_end) / (1.0 - h_end).max(1e-6);
                    (-DECAY_LN_60DB * f64::from(du)).exp() as f32
                }
            }
            EnvMode::Adsr => {
                let a = seg(p.attack_ms).clamp(0.03, 0.30);
                let d = seg(p.decay_ms).clamp(0.05, 0.30);
                let s = if one_shot { 0.0 } else { p.sustain };
                if one_shot {
                    let t_a = a / (a + d);
                    if u <= t_a {
                        u / t_a.max(1e-6)
                    } else if u >= 1.0 - 1e-6 {
                        0.0
                    } else {
                        let du = (u - t_a) / (1.0 - t_a).max(1e-6);
                        (-DECAY_LN_60DB * f64::from(du)).exp() as f32
                    }
                } else {
                    let r = seg(p.release_ms).clamp(0.05, 0.30);
                    let hold = (1.0 - a - d - r).max(0.14);
                    let sum = a + d + hold + r;
                    let t_a = a / sum;
                    let t_d = (a + d) / sum;
                    let t_h = (a + d + hold) / sum;
                    if u <= t_a {
                        u / t_a.max(1e-6)
                    } else if u <= t_d {
                        let du = (u - t_a) / (t_d - t_a).max(1e-6);
                        s + (1.0 - s) * (-DECAY_LN_60DB * f64::from(du)).exp() as f32
                    } else if u <= t_h {
                        s
                    } else if u >= 1.0 - 1e-6 {
                        0.0
                    } else {
                        let du = (u - t_h) / (1.0 - t_h).max(1e-6);
                        s * (-DECAY_LN_60DB * f64::from(du)).exp() as f32
                    }
                }
            }
        }
    };

    let eval_at_x = |x: f32| -> f32 {
        if x < x_delay_end {
            return 0.0;
        }
        if x < tail_start && pre_bursts > 0 {
            let local = (x - x_delay_end) / burst_w.max(1e-6);
            let frac = (local - local.floor()).clamp(0.0, 1.0);
            if p.mode == EnvMode::HoldDecay {
                let h = (p.hold_ms.min(p.burst_spacing_ms * 0.25) / p.burst_spacing_ms.max(2.0))
                    .clamp(0.0, 0.25);
                if frac <= h {
                    return 1.0;
                }
                let du = (frac - h) / (1.0 - h).max(1e-6);
                return (-DECAY_LN_60DB * 0.85 * f64::from(du)).exp() as f32;
            } else {
                let atk_f = 0.12_f32;
                if frac <= atk_f {
                    return frac / atk_f;
                }
                let du = (frac - atk_f) / (1.0 - atk_f);
                return (-DECAY_LN_60DB * 0.85 * f64::from(du)).exp() as f32;
            }
        }
        let u = ((x - tail_start) / tail_w.max(1e-6)).clamp(0.0, 1.0);
        eval_tail(u)
    };

    // Collect mandatory exact feature x-coordinates (pre-delay corner, every burst peak/valley,
    // tail start, tail peak, and endpoint), then fill remaining budget uniformly.
    let mut xs = Vec::with_capacity(n + pre_bursts * 2 + 4);
    xs.push(0.0_f32);
    if w_delay > 0.0 {
        xs.push((x_delay_end - 1e-4).max(0.0));
        xs.push(x_delay_end);
    }
    for b in 0..pre_bursts {
        let bx = x_delay_end + b as f32 * burst_w;
        let peak_x = if p.mode == EnvMode::HoldDecay {
            bx + 1e-4
        } else {
            bx + burst_w * 0.12
        };
        xs.push(peak_x.min(1.0));
        xs.push((bx + burst_w - 1e-4).clamp(0.0, 1.0));
    }
    xs.push(tail_start);
    match p.mode {
        EnvMode::HoldDecay => {
            if p.hold_ms > 0.01 {
                let w_h = seg(p.hold_ms).clamp(0.04, 0.35);
                let w_d = seg(p.decay_ms).clamp(0.15, 0.85);
                let h_end = w_h / (w_h + w_d);
                xs.push((tail_start + h_end * tail_w).clamp(0.0, 1.0));
            }
        }
        EnvMode::Adsr => {
            let a = seg(p.attack_ms).clamp(0.03, 0.30);
            let d = seg(p.decay_ms).clamp(0.05, 0.30);
            if one_shot {
                let t_a = a / (a + d);
                xs.push((tail_start + t_a * tail_w).clamp(0.0, 1.0));
            } else {
                let r = seg(p.release_ms).clamp(0.05, 0.30);
                let hold = (1.0 - a - d - r).max(0.14);
                let sum = a + d + hold + r;
                xs.push((tail_start + (a / sum) * tail_w).clamp(0.0, 1.0));
                xs.push((tail_start + ((a + d) / sum) * tail_w).clamp(0.0, 1.0));
                xs.push((tail_start + ((a + d + hold) / sum) * tail_w).clamp(0.0, 1.0));
            }
        }
    }
    xs.push(1.0_f32);

    let extra = n.saturating_sub(xs.len());
    for i in 1..=extra {
        xs.push(i as f32 / (extra + 1) as f32);
    }
    xs.sort_by(f32::total_cmp);
    // Keep exact length `n` if `xs` exceeded `n` (only possible when `n` is very small).
    if xs.len() > n {
        let mut trimmed = Vec::with_capacity(n);
        for i in 0..n {
            let idx = i * (xs.len() - 1) / (n - 1);
            if let Some(&x) = xs.get(idx) {
                trimmed.push(x);
            }
        }
        xs = trimmed;
    }

    xs.into_iter()
        .enumerate()
        .map(|(i, x)| {
            let y = if i + 1 == n {
                0.0
            } else if i == 0 && w_delay == 0.0 && p.mode == EnvMode::HoldDecay {
                1.0
            } else {
                eval_at_x(x).clamp(0.0, 1.0)
            };
            (x.clamp(0.0, 1.0), y)
        })
        .collect()
}

/// Sample-accurate rhythmic step envelope shared by `RhythmicFilter` and UI previews.
///
/// Uses an exact coupled 2-stage 1-pole ODE (`tau_decay = env_decay_ms`, `tau_atk = 1.5 ms`
/// snappy or `18.0 ms` smooth-attack) for BOTH real-time audio and analytical preview curves.
#[derive(Clone, Copy, Debug)]
pub struct RhythmicEnv {
    sample_rate: f64,
    pattern: CompiledFilterPattern,
    decay_coef: f64,
    cached_decay_tau_bits: u64,
    fast_attack: f64,
    smooth_attack: f64,
    env_raw: f64,
    env_smooth: f64,
    song_pos: f64,
    steps_per_sample: f64,
    last_pat_step: u64,
    last_ctrl_pos: f64,
    transport_running: bool,
    clock_synced: bool,
}

impl RhythmicEnv {
    /// Crisp percussive attack time constant (1.5 ms).
    pub const FAST_ATTACK_MS: f32 = 1.5;
    /// Smooth wah/sweep attack time constant (18.0 ms — exact match between DSP & UI!).
    pub const SMOOTH_ATTACK_MS: f32 = 18.0;
    /// Drift threshold (in 16th-note steps) before snapping song position on seek/loop.
    const SEEK_THRESHOLD_STEPS: f64 = 0.02;
    /// The decay an envelope is made with, and takes for one that is not a number, in
    /// milliseconds.
    pub const DEFAULT_DECAY_MS: f32 = 240.0;

    /// A decay held to [`bounds::ENV_DECAY_MS`]: one past either end is that end, and
    /// one that is not a number is [`Self::DEFAULT_DECAY_MS`].
    #[inline]
    fn held_decay_ms(env_decay_ms: f32) -> f32 {
        let (shortest, longest) = bounds::ENV_DECAY_MS.into_inner();
        sanitize_clamp(env_decay_ms, shortest, longest, Self::DEFAULT_DECAY_MS)
    }

    /// A decay held as [`Self::held_decay_ms`] holds it, in seconds.
    #[inline]
    fn held_decay_sec(env_decay_ms: f32) -> f64 {
        f64::from(Self::held_decay_ms(env_decay_ms)) * 0.001
    }

    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let default_ms = Self::DEFAULT_DECAY_MS;
        Self {
            sample_rate: sr,
            pattern: CompiledFilterPattern::default(),
            decay_coef: one_pole_decay_ms(default_ms, sr),
            cached_decay_tau_bits: f64::from(default_ms).to_bits(),
            fast_attack: one_pole_coeff_ms(Self::FAST_ATTACK_MS, sr),
            smooth_attack: one_pole_coeff_ms(Self::SMOOTH_ATTACK_MS, sr),
            env_raw: 0.0,
            env_smooth: 0.0,
            song_pos: 0.0,
            steps_per_sample: 1.0 / (Bpm::DEFAULT.step_seconds() * sr),
            last_pat_step: u64::MAX,
            last_ctrl_pos: f64::NAN,
            transport_running: false,
            clock_synced: false,
        }
    }

    pub fn reset(&mut self) {
        self.env_raw = 0.0;
        self.env_smooth = 0.0;
        self.last_pat_step = u64::MAX;
        self.last_ctrl_pos = f64::NAN;
        self.transport_running = false;
        self.clock_synced = false;
    }

    /// Update pattern and decay time without disturbing clock synchronization. A decay
    /// past either end of [`bounds::ENV_DECAY_MS`] is that end, and one that is not a
    /// number is [`Self::DEFAULT_DECAY_MS`].
    pub fn set_pattern(&mut self, compiled: CompiledFilterPattern, env_decay_ms: f32) {
        self.pattern = compiled;
        let ms = Self::held_decay_ms(env_decay_ms);
        let tau_bits = f64::from(ms).to_bits();
        if tau_bits != self.cached_decay_tau_bits {
            self.cached_decay_tau_bits = tau_bits;
            self.decay_coef = one_pole_decay_ms(ms, self.sample_rate);
        }
    }

    /// Synchronize the rhythmic envelope to the transport clock (called once per control block).
    ///
    /// - Tight `0.02`-step drift tolerance prevents phase lag and jumps.
    /// - Immediately halts advancement on transport stop (zero 2-block overrun!).
    /// - Avoids double-triggering on stop, resume, or minor PLL drift correction.
    pub fn sync_song_pos(
        &mut self,
        compiled: CompiledFilterPattern,
        env_decay_ms: f32,
        song_pos: f64,
        bpm: Bpm,
    ) {
        self.set_pattern(compiled, env_decay_ms);
        self.steps_per_sample = 1.0 / (bpm.step_seconds() * self.sample_rate);
        let pos = sanitize_at_least(song_pos, 0.0);

        if !self.clock_synced {
            self.song_pos = pos;
            self.last_ctrl_pos = pos;
            self.last_pat_step = u64::MAX;
            self.transport_running = true;
            self.clock_synced = true;
            return;
        }

        if (pos - self.last_ctrl_pos).abs() < 1e-9 {
            // Transport stopped/paused: stop immediately without advancing or re-triggering.
            self.transport_running = false;
            self.song_pos = pos;
            return;
        }

        let was_stopped = !self.transport_running;
        self.transport_running = true;
        let delta = pos - self.song_pos;
        if delta.abs() > Self::SEEK_THRESHOLD_STEPS {
            // Genuine seek, loop wrap, or resume at a new position.
            let backward_or_big_jump = delta < -Self::SEEK_THRESHOLD_STEPS || delta > 0.5;
            self.song_pos = pos;
            if backward_or_big_jump && !was_stopped {
                self.last_pat_step = u64::MAX;
            } else if was_stopped {
                let (new_pat_step, _, _) = self.pattern.step_at(pos);
                if new_pat_step != self.last_pat_step {
                    self.last_pat_step = u64::MAX;
                }
            }
        } else {
            // Gentle PLL pull eliminates tiny floating-point clock drift without skipping steps.
            self.song_pos += delta * 0.25;
        }
        self.last_ctrl_pos = pos;
    }

    /// Advance one audio sample and return the smoothed envelope level in `[0.0, 1.0]`.
    #[inline]
    pub fn next_sample(&mut self) -> f64 {
        if self.transport_running {
            let (pat_step, _, vel) = self.pattern.step_at(self.song_pos);
            if pat_step != self.last_pat_step {
                self.last_pat_step = pat_step;
                if vel > 0 {
                    self.env_raw = f64::from(vel) / 127.0;
                }
            }
            self.song_pos += self.steps_per_sample;
        }
        self.env_raw *= self.decay_coef;
        if self.env_raw < 1e-12 {
            self.env_raw = 0.0;
        }
        let atk = if self.pattern.smooth_attack {
            self.smooth_attack
        } else {
            self.fast_attack
        };
        self.env_smooth += (self.env_raw - self.env_smooth) * atk;
        if self.env_smooth < 1e-12 {
            self.env_smooth = 0.0;
        }
        self.env_smooth
    }

    /// Current smoothed envelope value without advancing state.
    #[inline]
    pub fn current(&self) -> f64 {
        self.env_smooth
    }

    /// Advance the rhythmic envelope across `frames` silent or idle-bypassed samples
    /// with bit-exact parity to [`RhythmicEnv::next_sample`], returning the final
    /// smoothed envelope level.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) -> f64 {
        if frames == 0 {
            return self.env_smooth;
        }
        if !self.transport_running && self.env_raw == 0.0 && self.env_smooth == 0.0 {
            return 0.0;
        }
        for _ in 0..frames {
            self.next_sample();
            if !self.transport_running && self.env_raw == 0.0 && self.env_smooth == 0.0 {
                break;
            }
        }
        self.env_smooth
    }

    /// Exact closed-form advance of the coupled 2-stage 1-pole ODE over `dt_sec`:
    /// `r'(t) = -r / tau_decay`, `s'(t) = (r - s) / tau_atk`.
    #[inline]
    fn advance_ode(raw: f64, smooth: f64, dt_sec: f64, tau_decay: f64, tau_atk: f64) -> (f64, f64) {
        if dt_sec <= 0.0 {
            return (raw, smooth);
        }
        let a = 1.0 / tau_decay;
        let b = 1.0 / tau_atk;
        let ea = (-a * dt_sec).exp();
        let eb = (-b * dt_sec).exp();
        let next_raw = raw * ea;
        let next_smooth = if (b - a).abs() > 1e-6 {
            smooth * eb + raw * (b / (b - a)) * (ea - eb)
        } else {
            (smooth + raw * b * dt_sec) * eb
        };
        (
            if next_raw < 1e-12 { 0.0 } else { next_raw },
            if next_smooth < 1e-12 {
                0.0
            } else {
                next_smooth
            },
        )
    }

    /// Deterministic analytical evaluation of `(active_slot, env_level_0_to_1)` at
    /// `song_step_16th`, matching [`RhythmicEnv::next_sample`] using the exact same
    /// `18 ms` smooth-attack / `1.5 ms` fast-attack and `env_decay_ms` ODE.
    pub fn eval_at(
        compiled: &CompiledFilterPattern,
        song_step_16th: f64,
        bpm: Bpm,
        env_decay_ms: f32,
    ) -> (usize, f32) {
        let len = usize::from(compiled.length).clamp(1, MAX_FILTER_ENV_STEPS);
        let pat_pos_f = sanitize_at_least(song_step_16th, 0.0) * compiled.steps_per_sixteenth();
        let abs_step = pat_pos_f.floor() as u64;
        let frac = (pat_pos_f - pat_pos_f.floor()).clamp(0.0, 1.0);
        let cur_slot = (abs_step % len as u64) as usize;

        let step_sec = bpm.step_seconds() / compiled.steps_per_sixteenth();
        let tau_decay = Self::held_decay_sec(env_decay_ms);
        let tau_atk = f64::from(if compiled.smooth_attack {
            Self::SMOOTH_ATTACK_MS
        } else {
            Self::FAST_ATTACK_MS
        }) * 0.001;

        let lookback = abs_step.min(64);
        let start = abs_step - lookback;
        let mut raw = 0.0_f64;
        let mut smooth = 0.0_f64;
        for s in start..=abs_step {
            let slot = (s % len as u64) as usize;
            let v = compiled.steps.get(slot).copied().unwrap_or(0);
            if v > 0 {
                raw = f64::from(v) / 127.0;
            }
            let dt = if s == abs_step {
                frac * step_sec
            } else {
                step_sec
            };
            (raw, smooth) = Self::advance_ode(raw, smooth, dt, tau_decay, tau_atk);
        }
        (cur_slot, smooth.clamp(0.0, 1.0) as f32)
    }

    /// Generate a steady-state preview contour across one full cycle of `compiled`
    /// (`len * points_per_step` samples in `[0.0, 1.0]`) sharing the exact same ODE math.
    pub fn preview(
        compiled: &CompiledFilterPattern,
        env_decay_ms: f32,
        bpm: Bpm,
        points_per_step: usize,
    ) -> Vec<f32> {
        let len = usize::from(compiled.length).clamp(1, MAX_FILTER_ENV_STEPS);
        let pps = points_per_step.max(1);
        let step_sec = bpm.step_seconds() / compiled.steps_per_sixteenth();
        let sub_dt = step_sec / pps as f64;
        let tau_decay = Self::held_decay_sec(env_decay_ms);
        let tau_atk = f64::from(if compiled.smooth_attack {
            Self::SMOOTH_ATTACK_MS
        } else {
            Self::FAST_ATTACK_MS
        }) * 0.001;

        // Warm up 1–2 cycles so loop wraparound matches steady-state playback.
        let warmup_steps = len.max(16);
        let mut raw = 0.0_f64;
        let mut smooth = 0.0_f64;
        for s in 0..warmup_steps {
            let slot = s % len;
            let v = compiled.steps.get(slot).copied().unwrap_or(0);
            if v > 0 {
                raw = f64::from(v) / 127.0;
            }
            (raw, smooth) = Self::advance_ode(raw, smooth, step_sec, tau_decay, tau_atk);
        }

        let mut out = Vec::with_capacity(len * pps);
        for &v in compiled.steps.iter().take(len) {
            if v > 0 {
                raw = f64::from(v) / 127.0;
            }
            for _ in 0..pps {
                (raw, smooth) = Self::advance_ode(raw, smooth, sub_dt, tau_decay, tau_atk);
                out.push(smooth.clamp(0.0, 1.0) as f32);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_position_before_the_start_with_no_number_or_no_end_is_the_start() {
        let mut steps = [0_u8; MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        steps[5] = 90;
        let pattern = CompiledFilterPattern {
            resolution: 16,
            length: 16,
            smooth_attack: false,
            steps,
        };
        // Synced to `position`, then again within the first step, where the clock has got
        // to from the start: one that went on from the start goes on, where one sent
        // elsewhere comes back and strikes the step again.
        let heard = |position: f64| {
            let mut env = RhythmicEnv::new(48_000.0);
            env.sync_song_pos(pattern, 240.0, position, Bpm::DEFAULT);
            let mut frames: Vec<u64> = (0..3_600).map(|_| env.next_sample().to_bits()).collect();
            env.sync_song_pos(pattern, 240.0, 0.6, Bpm::DEFAULT);
            frames.extend((0..7_200).map(|_| env.next_sample().to_bits()));
            let drawn = RhythmicEnv::eval_at(&pattern, position, Bpm::DEFAULT, 240.0);
            (frames, drawn)
        };
        let start = heard(0.0);
        for before in [-0.0, -1e-300, -0.25, -3.0, f64::MIN, f64::NEG_INFINITY] {
            assert!(heard(before) == start, "{before}");
        }
        for unreadable in [f64::NAN, f64::INFINITY] {
            assert!(heard(unreadable) == start, "{unreadable}");
        }
        // A position after the start is that position, however small.
        assert!(heard(1.25) != start);
        for before in [-0.0, -3.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(pattern.step_at(before), pattern.step_at(0.0), "{before}");
        }
        assert_eq!(pattern.step_at(5.5), (5, 5, 90));
        assert_eq!(
            heard(1.25).1,
            RhythmicEnv::eval_at(&pattern, 1.25, Bpm::DEFAULT, 240.0)
        );
        // The position is held bit for bit: itself after the start, the start's own
        // zero otherwise.
        for (position, held) in [
            (1.25_f64, 1.25_f64),
            (1e-300, 1e-300),
            (-0.0, 0.0),
            (-2.0, 0.0),
            (f64::NAN, 0.0),
            (f64::INFINITY, 0.0),
        ] {
            assert_eq!(sanitize_at_least(position, 0.0).to_bits(), held.to_bits());
        }
    }

    #[test]
    fn adsr_retrigger_is_click_free_and_one_shot_terminates() {
        let sr = 48_000.0;
        let mut env = AdsrState::new(sr, 5.0, 40.0, 80.0, TriggerMode::Gate);
        let mut last = 0.0;
        for _ in 0..500 {
            last = env.next(0.6);
        }
        assert!(last > 0.5);
        // Zero-click retrigger preserves current level instead of dropping to 0.
        env.retrigger(sr, 10.0, 40.0, 80.0, TriggerMode::Gate);
        let after = env.next(0.6);
        assert!(
            (after - last).abs() < 0.05 && after >= last,
            "retrigger dropped level: before={last}, after={after}"
        );

        let mut os = AdsrState::new(sr, 2.0, 20.0, 500.0, TriggerMode::OneShot);
        for _ in 0..4000 {
            os.next(0.8);
        }
        assert!(os.is_done());
        assert_eq!(os.level(), 0.0);
    }

    #[test]
    fn eval_adsr_curve_is_exponential_and_honors_one_shot() {
        let gate = eval_adsr_curve(10.0, 200.0, 0.4, 300.0, false, 64);
        assert_eq!(gate.len(), 64);
        assert_eq!(gate.first().unwrap().0, 0.0);
        assert_eq!(gate.first().unwrap().1, 0.0);
        assert_eq!(gate.last().unwrap().0, 1.0);
        assert_eq!(gate.last().unwrap().1, 0.0);
        // Monotonic x and reaches exact peak 1.0.
        for w in gate.windows(2) {
            assert!(w[1].0 >= w[0].0);
        }
        assert!(gate.iter().any(|&(_, y)| (y - 1.0).abs() < 1e-6));

        // Exponential decay curves below the straight chord connecting peak (1.0) to sustain (0.4).
        let peak_idx = gate
            .iter()
            .position(|&(_, y)| (y - 1.0).abs() < 1e-6)
            .unwrap();
        let mid_decay = gate[peak_idx + 4];
        assert!(mid_decay.1 < 0.9 && mid_decay.1 > 0.39);

        // OneShot decays directly to 0 without sustain plateau.
        let os = eval_adsr_curve(10.0, 200.0, 0.8, 300.0, true, 64);
        assert_eq!(os.len(), 64);
        assert_eq!(os.last().unwrap().1, 0.0);
        // After midpoint of decay, level should be well below ignored sustain=0.8.
        let late = os[os.len() * 3 / 4].1;
        assert!(late < 0.3, "OneShot should ignore sustain=0.8, got {late}");
    }

    #[test]
    fn rhythmic_env_realtime_matches_analytical_preview_and_stops_cleanly() {
        let sr = 48_000.0;
        let bpm = 120.0;
        let decay_ms = 180.0_f32;
        let mut pulse_steps = [0u8; MAX_FILTER_ENV_STEPS];
        pulse_steps[0] = 127;
        let mut swell_steps = [0u8; MAX_FILTER_ENV_STEPS];
        swell_steps[..16].copy_from_slice(&[
            4, 15, 29, 44, 60, 72, 86, 101, 115, 101, 86, 72, 58, 44, 29, 15,
        ]);
        let test_patterns = [
            (
                "snappy_pulse",
                CompiledFilterPattern {
                    resolution: 16,
                    length: 16,
                    smooth_attack: false,
                    steps: pulse_steps,
                },
            ),
            (
                "smooth_swell",
                CompiledFilterPattern {
                    resolution: 16,
                    length: 16,
                    smooth_attack: true,
                    steps: swell_steps,
                },
            ),
        ];
        for (label, pat) in test_patterns {
            let mut env = RhythmicEnv::new(sr);
            let step_samples = (sr * 15.0 / bpm) as usize;
            let total_steps = 8;
            let mut max_err = 0.0_f64;
            for i in 0..(step_samples * total_steps) {
                let song_pos = i as f64 / step_samples as f64;
                if i % 64 == 0 {
                    env.sync_song_pos(pat, decay_ms, song_pos, Bpm::clamped(bpm));
                }
                let rt = env.next_sample();
                if i % 1000 == 500 {
                    let (_, pred) =
                        RhythmicEnv::eval_at(&pat, song_pos, Bpm::clamped(bpm), decay_ms);
                    max_err = max_err.max((rt - f64::from(pred)).abs());
                }
            }
            assert!(
                max_err < 0.03,
                "pattern {label}: RT vs analytical max error {max_err}"
            );

            // Stopping transport halts immediately without double-triggering.
            let stop_pos = 8.0;
            env.sync_song_pos(pat, decay_ms, stop_pos, Bpm::clamped(bpm));
            env.sync_song_pos(pat, decay_ms, stop_pos, Bpm::clamped(bpm));
            let before = env.current();
            for _ in 0..500 {
                env.next_sample();
            }
            assert!(
                env.current() <= before + 1e-4,
                "stopped transport must not double-trigger"
            );

            let preview = RhythmicEnv::preview(&pat, decay_ms, Bpm::clamped(bpm), 4);
            assert_eq!(preview.len(), usize::from(pat.length) * 4);
            assert!(preview
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
        }
    }

    #[test]
    fn modular_env_delay_multi_burst_hold_decay_choke_and_curve_preview() {
        let sr = 48_000.0;

        // 2. Pre-delay stays silent for delay_ms then fires cleanly.
        let delay_params = ModularEnvParams {
            mode: EnvMode::HoldDecay,
            hold_ms: 2.0,
            decay_ms: 40.0,
            trigger_mode: TriggerMode::OneShot,
            delay_ms: 10.0,
            bursts: 1,
            ..ModularEnvParams::default()
        };
        let mut env = ModularEnv::new(sr, delay_params);
        let delay_frames = (0.010 * sr) as usize; // 480 frames
        for i in 0..delay_frames {
            assert_eq!(
                env.next(0.0),
                0.0,
                "frame {i} inside pre-delay must be silent"
            );
            assert!(!env.is_done());
        }
        let first_active = env.next(0.0);
        assert!(
            (first_active - 1.0).abs() < 1e-6,
            "HoldDecay must peak at 1.0 right after pre-delay, got {first_active}"
        );

        // Gate release during pre-delay cancels trigger cleanly.
        let mut gated_delay = ModularEnv::new(
            sr,
            ModularEnvParams {
                trigger_mode: TriggerMode::Gate,
                ..delay_params
            },
        );
        for _ in 0..100 {
            assert_eq!(gated_delay.next(0.0), 0.0);
        }
        gated_delay.release();
        assert!(gated_delay.is_done());
        for _ in 0..1000 {
            assert_eq!(gated_delay.next(0.0), 0.0);
        }

        // 3. Multi-burst clap envelope (4 bursts @ 10 ms spacing, 180 ms final tail).
        let clap = ModularEnvParams {
            mode: EnvMode::HoldDecay,
            hold_ms: 0.5,
            decay_ms: 180.0,
            trigger_mode: TriggerMode::OneShot,
            delay_ms: 0.0,
            bursts: 4,
            burst_spacing_ms: 10.0,
            ..ModularEnvParams::default()
        };
        let mut clap_env = ModularEnv::new(sr, clap);
        let spacing = (0.010 * sr) as usize;
        let mut peak_frames = Vec::new();
        let mut prev = 0.0;
        for i in 0..(spacing * 5) {
            let v = clap_env.next(0.0);
            if v >= 0.999 && prev < 0.9 {
                peak_frames.push(i);
            }
            prev = v;
        }
        assert_eq!(
            peak_frames.len(),
            4,
            "4-burst clap should emit 4 distinct attacks, got {peak_frames:?}"
        );
        assert!(
            !clap_env.is_done(),
            "final 180ms tail should still be ringing after 50ms"
        );
        // Choke cuts remaining tail cleanly in ~3.5 ms.
        clap_env.choke(sr);
        for _ in 0..400 {
            clap_env.next(0.0);
        }
        assert!(clap_env.is_done(), "choke must terminate envelope quickly");

        // 4. eval_modular_env_curve matches eval_adsr_curve for plain ADSR and captures bursts/delay.
        let plain = ModularEnvParams::default();
        assert_eq!(
            eval_modular_env_curve(plain, 64),
            eval_adsr_curve(
                plain.attack_ms,
                plain.decay_ms,
                plain.sustain,
                plain.release_ms,
                false,
                64
            )
        );
        let clap_curve = eval_modular_env_curve(clap, 64);
        assert_eq!(clap_curve.len(), 64);
        assert!(clap_curve.windows(2).all(|w| w[1].0 >= w[0].0));
        assert!(clap_curve
            .iter()
            .all(|&(x, y)| x.is_finite() && y.is_finite() && (0.0..=1.0).contains(&y)));
        assert_eq!(clap_curve.last().unwrap().1, 0.0);
        let peak_count = clap_curve.iter().filter(|&&(_, y)| y > 0.95).count();
        assert!(
            peak_count >= 4,
            "clap visual curve should preserve all 4 burst peaks, got {peak_count}"
        );

        let delayed_curve = eval_modular_env_curve(delay_params, 64);
        assert_eq!(delayed_curve.len(), 64);
        assert_eq!(delayed_curve[0], (0.0, 0.0));
        assert_eq!(delayed_curve.last().unwrap().1, 0.0);
    }

    #[test]
    fn rhythmic_env_eval_and_preview_sanitize_nan_decay() {
        let mut pat = CompiledFilterPattern {
            length: 4,
            ..CompiledFilterPattern::default()
        };
        pat.steps[0] = 127;
        pat.steps[2] = 96;

        let (slot, val) = RhythmicEnv::eval_at(&pat, 0.5, Bpm::DEFAULT, f32::NAN);
        assert!(slot < 4 && val.is_finite() && (0.0..=1.0).contains(&val));

        let prev = RhythmicEnv::preview(&pat, f32::NAN, Bpm::DEFAULT, 8);
        assert_eq!(prev.len(), 32);
        assert!(prev
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }

    #[test]
    fn choke_and_hold_decay_silence_floor_stay_aligned_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let choke_frames = (CHOKE_MS * 0.001 * sr).round() as usize;

            // 1. AdsrState choke decays at CHOKE_MS to -60 dB and finishes cleanly.
            let mut adsr = AdsrState::new(sr, 0.5, 40.0, 500.0, TriggerMode::Gate);
            for _ in 0..((sr * 0.002) as usize) {
                adsr.next(1.0);
            }
            assert!((adsr.level() - 1.0).abs() < 1e-6);
            adsr.choke(sr);
            let mut prev = adsr.level();
            for _ in 0..(choke_frames.saturating_sub(1)) {
                let v = adsr.next(1.0);
                assert!(v <= prev && !adsr.is_done());
                prev = v;
            }
            assert!(
                (prev - 1e-3).abs() < 1e-3,
                "sr={sr}: expected ~-60 dB near end of CHOKE_MS, got {prev}"
            );
            assert_eq!(adsr.next(1.0), 0.0);
            assert!(adsr.is_done());

            // 2. ModularEnv HoldDecay choke uses identical CHOKE_MS rate and terminates at TAIL_SILENCE_FLOOR.
            let mut mod_hd = ModularEnv::new(
                sr,
                ModularEnvParams {
                    mode: EnvMode::HoldDecay,
                    hold_ms: 50.0,
                    decay_ms: 500.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..ModularEnvParams::default()
                },
            );
            let _ = mod_hd.next(0.0);
            mod_hd.choke(sr);
            for _ in 0..choke_frames {
                let _ = mod_hd.next(0.0);
            }
            assert!(
                (mod_hd.level() - 1e-3).abs() < 5e-4,
                "sr={sr}: HoldDecay choke after CHOKE_MS expected ~1e-3, got {}",
                mod_hd.level()
            );
            let full_drain = (CHOKE_MS * 0.001 * 2.5 * sr).ceil() as usize;
            for _ in 0..full_drain {
                let _ = mod_hd.next(0.0);
            }
            assert!(mod_hd.is_done(), "sr={sr}: HoldDecay choke must complete");
            assert_eq!(mod_hd.level(), 0.0);

            // 3. Standalone HoldDecayEnv flushes cleanly to 0.0 once below TAIL_SILENCE_FLOOR.
            let mut hd = HoldDecayEnv::new(sr, 0.0, 20.0);
            let mut saw_floor_flush = false;
            let limit = (sr * 0.08) as usize;
            for _ in 0..limit {
                let _ = hd.next_sample();
                let lvl = hd.level();
                assert!(lvl == 0.0 || lvl >= TAIL_SILENCE_FLOOR);
                if lvl == 0.0 {
                    saw_floor_flush = true;
                    break;
                }
            }
            assert!(
                saw_floor_flush,
                "sr={sr}: HoldDecayEnv must flush cleanly at TAIL_SILENCE_FLOOR"
            );
        }
    }

    #[test]
    fn modular_env_retrigger_with_delay_avoids_hard_zero_click_and_cross_mode_adopt_is_smooth() {
        let sr = 48_000.0;

        // 1. Retrigger with delay_ms > 0 decays active output smoothly instead of dropping to 0.0.
        let mut env = ModularEnv::new(
            sr,
            ModularEnvParams {
                mode: EnvMode::Adsr,
                attack_ms: 1.0,
                decay_ms: 50.0,
                sustain: 0.8,
                release_ms: 20.0,
                delay_ms: 0.0,
                ..ModularEnvParams::default()
            },
        );
        for _ in 0..((sr * 0.08) as usize) {
            let _ = env.next(0.8);
        }
        let before = env.level();
        assert!(
            (before - 0.8).abs() < 0.05,
            "expected ~0.8 sustain, got {before}"
        );
        env.retrigger(
            sr,
            ModularEnvParams {
                mode: EnvMode::Adsr,
                attack_ms: 5.0,
                decay_ms: 100.0,
                sustain: 0.8,
                release_ms: 20.0,
                delay_ms: 10.0,
                ..ModularEnvParams::default()
            },
        );
        let first_after = env.next(0.8);
        assert!(
            (first_after - before).abs() < 0.05 && first_after > 0.7,
            "retrigger with delay_ms > 0 must not click to 0.0: before={before}, first_after={first_after}"
        );
        // Step through the entire pre-delay and into the delayed attack: no sharp click anywhere.
        let mut prev = first_after;
        for _ in 0..800 {
            let cur = env.next(0.8);
            assert!(
                (cur - prev).abs() < 0.05,
                "discontinuity during delayed retrigger: prev={prev}, cur={cur}"
            );
            prev = cur;
        }
        assert!(
            prev > 0.5,
            "delayed retrigger must fire its burst and rise cleanly"
        );

        // 2. adopt_progress_from across Adsr -> HoldDecay must preserve sounding level (no instant death).
        let mut adsr_src = ModularEnv::new(
            sr,
            ModularEnvParams {
                mode: EnvMode::Adsr,
                attack_ms: 1.0,
                decay_ms: 40.0,
                sustain: 0.7,
                release_ms: 80.0,
                ..ModularEnvParams::default()
            },
        );
        for _ in 0..((sr * 0.05) as usize) {
            let _ = adsr_src.next(0.7);
        }
        let src_lvl = adsr_src.level();
        let mut hd_dst = ModularEnv::new(
            sr,
            ModularEnvParams {
                mode: EnvMode::HoldDecay,
                hold_ms: 10.0,
                decay_ms: 200.0,
                ..ModularEnvParams::default()
            },
        );
        hd_dst.adopt_progress_from(adsr_src);
        assert!(
            !hd_dst.is_done(),
            "Adsr -> HoldDecay adopt must not mark active voice done"
        );
        let hd_first = hd_dst.next(0.0);
        assert!(
            (hd_first - src_lvl).abs() < 0.02,
            "Adsr -> HoldDecay adopt must continue from live level: src={src_lvl}, got={hd_first}"
        );

        // 3. adopt_progress_from across HoldDecay -> Adsr must continue from live level (no reset to 0).
        let mut hd_src = ModularEnv::new(
            sr,
            ModularEnvParams {
                mode: EnvMode::HoldDecay,
                hold_ms: 5.0,
                decay_ms: 200.0,
                ..ModularEnvParams::default()
            },
        );
        for _ in 0..((sr * 0.02) as usize) {
            let _ = hd_src.next(0.0);
        }
        let hd_lvl = hd_src.level();
        assert!(hd_lvl > 0.3);
        let mut adsr_dst = ModularEnv::new(
            sr,
            ModularEnvParams {
                mode: EnvMode::Adsr,
                attack_ms: 50.0,
                decay_ms: 200.0,
                sustain: 0.2,
                release_ms: 80.0,
                ..ModularEnvParams::default()
            },
        );
        adsr_dst.adopt_progress_from(hd_src);
        let adsr_first = adsr_dst.next(0.2);
        assert!(
            (adsr_first - hd_lvl).abs() < 0.02,
            "HoldDecay -> Adsr adopt must continue smoothly: src={hd_lvl}, got={adsr_first}"
        );
    }

    #[test]
    fn the_decay_of_a_rhythmic_envelope_is_held_to_its_range_and_one_that_is_no_number_is_its_default(
    ) {
        let mut steps = [0u8; MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        let pattern = CompiledFilterPattern {
            resolution: 16,
            length: 16,
            smooth_attack: false,
            steps,
        };
        let swept = |decay_ms: f32| {
            let mut env = RhythmicEnv::new(48_000.0);
            env.sync_song_pos(pattern, decay_ms, 0.0, Bpm::DEFAULT);
            let heard: Vec<f64> = (0..24_000).map(|_| env.next_sample()).collect();
            let drawn = RhythmicEnv::eval_at(&pattern, 0.75, Bpm::DEFAULT, decay_ms);
            (heard, drawn)
        };
        let (shortest, longest) = bounds::ENV_DECAY_MS.into_inner();
        assert!(swept(shortest) != swept(longest));
        for past in [longest * 2.0, 1e30, f32::MAX, f32::INFINITY] {
            assert!(swept(past) == swept(longest), "{past} is the longest");
        }
        for past in [shortest * 0.5, 0.0, -5.0, f32::NEG_INFINITY] {
            assert!(swept(past) == swept(shortest), "{past} is the shortest");
        }
        assert!(swept(f32::NAN) == swept(RhythmicEnv::DEFAULT_DECAY_MS));
    }

    #[test]
    fn an_endless_envelope_time_is_the_longest_and_one_that_is_not_a_number_the_shortest() {
        let sr = 48_000.0;
        let hold_decay = |hold_ms: f32, decay_ms: f32, frames: usize| {
            let mut env = HoldDecayEnv::new(sr, hold_ms, decay_ms);
            (0..frames).map(|_| env.next_sample()).collect::<Vec<_>>()
        };
        // A hold: an endless one is its longest, and one that is no number is none.
        let held = hold_decay(f32::INFINITY, 10.0, 250_000);
        assert!(held == hold_decay(5_000.0, 10.0, 250_000));
        assert!(held[239_999] == 1.0 && held[249_999] < 1e-3);
        assert!(hold_decay(f32::NAN, 10.0, 4_800) == hold_decay(0.0, 10.0, 4_800));
        // A decay: an endless one never falls, and one that is no number is the shortest.
        assert!(hold_decay(0.0, f32::INFINITY, 96_000)
            .iter()
            .all(|&level| level == 1.0));
        assert!(hold_decay(0.0, f32::NAN, 480) == hold_decay(0.0, 1.0, 480));

        // Held for `frames`, then let go for as many.
        let adsr = |attack_ms: f32, decay_ms: f32, release_ms: f32, frames: usize| {
            let mut env = AdsrState::new(sr, attack_ms, decay_ms, release_ms, TriggerMode::Gate);
            let mut heard: Vec<f64> = (0..frames).map(|_| env.next(0.5)).collect();
            env.release();
            heard.extend((0..frames).map(|_| env.next(0.5)));
            heard
        };
        // An endless attack never arrives; one that is no number is the shortest.
        let rising = adsr(f32::INFINITY, 10.0, 10.0, 48_000);
        assert!(rising[47_999] < 1e-6, "{}", rising[47_999]);
        assert!(adsr(f32::NAN, 10.0, 10.0, 4_800) == adsr(0.1, 10.0, 10.0, 4_800));
        // An endless decay stays at the top, and an endless release where it was let go.
        let decaying = adsr(0.1, f32::INFINITY, 10.0, 48_000);
        assert!(decaying[47_999] == 1.0, "{}", decaying[47_999]);
        let releasing = adsr(0.1, 1.0, f32::INFINITY, 48_000);
        assert!(releasing[95_999] == 0.5, "{}", releasing[95_999]);
        assert!(adsr(0.1, f32::NAN, f32::NAN, 4_800) == adsr(0.1, 0.1, 0.1, 4_800));

        // Drawn, an endless stage is as long as one drawn can be, and one that is no
        // number as short.
        let drawn = |attack_ms: f32, decay_ms: f32, release_ms: f32| {
            eval_adsr_curve(attack_ms, decay_ms, 0.5, release_ms, false, 64)
        };
        let endless = f32::INFINITY;
        assert!(drawn(endless, endless, endless) == drawn(1e9, 1e9, 1e9));
        assert!(drawn(f32::NAN, f32::NAN, f32::NAN) == drawn(0.0, 0.0, 0.0));
    }
}
