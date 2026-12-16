//! Studio dynamics processors: shared soft-knee gain computer, stereo-linked
//! feed-forward [`Compressor`], and stereo-linked lookahead brickwall [`Limiter`].
//!
//! Both processors smooth gain reduction in the dB domain after the gain computer,
//! and [`Limiter`] advances its lookahead buffer continuously across bypass so
//! plugin delay compensation stays constant without stale bursts.

use crate::bounds;
use crate::fade::{BypassFader, BypassStep, TAIL_SILENCE_FLOOR};
use crate::finite::{sanitize_at_least, sanitize_clamp, sanitize_frame};
use crate::float::Float;
use crate::gain::mix_stereo;
use crate::level::{db_to_lin, lin_to_db};
use crate::rate::sanitize_sample_rate;
use crate::smooth::{one_pole_decay_ms, Pace, Smoother, GLIDE_MS, LN_100};

/// Zero-allocation stereo-linked feed-forward bus/master compressor with soft knee,
/// makeup gain, and parallel mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressorPatch {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub mix: f32,
}

impl CompressorPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        threshold_db: -14.0,
        ratio: 4.0,
        attack_ms: 8.0,
        release_ms: 120.0,
        makeup_db: 2.0,
        mix: 1.0,
    };
}

impl Default for CompressorPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Zero-allocation stereo-linked lookahead brickwall peak limiter with input drive,
/// configurable release, and parallel mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimiterPatch {
    pub ceiling_db: f32,
    pub input_drive_db: f32,
    pub release_ms: f32,
    pub mix: f32,
}

impl LimiterPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        ceiling_db: -0.3,
        input_drive_db: 0.0,
        release_ms: 80.0,
        mix: 1.0,
    };
}

impl Default for LimiterPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Soft knee width of Cadence's studio `Compressor` (6.0 dB).
pub const COMPRESSOR_KNEE_DB: f32 = 6.0;
/// Soft knee width of Cadence's studio `Limiter` (2.0 dB).
pub const LIMITER_KNEE_DB: f32 = 2.0;
/// Lookahead window of Cadence's brickwall `Limiter` (1.5 ms).
pub const LIMITER_LOOKAHEAD_SEC: f64 = 0.0015;
/// Gain-reduction floor in dB below which smoothed GR snaps cleanly to `0.0`
/// (shared by [`Compressor`] and [`Limiter`]).
const GR_DB_SILENCE_FLOOR: f64 = 1e-6;

/// Lookahead delay in samples for [`Limiter`] at `sample_rate` Hz (single source of
/// truth shared with `EffectDevice::latency_frames`).
#[inline]
pub fn limiter_lookahead_frames(sample_rate: f64) -> usize {
    let sr = sanitize_sample_rate(sample_rate);
    ((sr * LIMITER_LOOKAHEAD_SEC).round() as usize).clamp(4, 1024)
}

/// Pure quadratic soft-knee gain reduction in dB (`>= 0.0`).
///
/// Single source of truth for `Compressor` (`knee_db = 6.0`, `ratio = 1..20`),
/// `Limiter` (`knee_db = 2.0`, `ratio = f64::INFINITY`), and UI transfer plots. A ratio
/// with no end above limits; one at or below unity, one with no end below, and one that
/// is not a number compress nothing. A knee under nothing, with no end, or that is not a
/// number is none, and the knee is hard.
#[inline]
pub fn soft_knee_gr_db<F: Float>(input_db: F, threshold_db: F, ratio: F, knee_db: F) -> F {
    if !input_db.is_finite() || !threshold_db.is_finite() {
        return F::ZERO;
    }
    let slope = if ratio.is_finite() {
        F::ONE - F::ONE / ratio.max(F::ONE)
    } else if ratio > F::ZERO {
        F::ONE
    } else {
        F::ZERO
    };
    let knee = sanitize_at_least(knee_db, F::ZERO);
    let over = input_db - threshold_db;
    if knee <= F::of(1e-6) {
        if over <= F::ZERO {
            F::ZERO
        } else {
            slope * over
        }
    } else {
        let half_knee = knee * F::of(0.5);
        if over <= -half_knee {
            F::ZERO
        } else if over >= half_knee {
            slope * over
        } else {
            let x = over + half_knee;
            slope * x * x / (F::of(2.0) * knee)
        }
    }
}

/// Stereo-linked feed-forward soft-knee compressor smoothing **`gr_db` after the
/// gain computer** (starting from `0.0 dB` with zero startup lag) and click-free
/// bypass crossfade. Zero heap allocations.
pub struct Compressor {
    sample_rate: f64,
    threshold_db: f64,
    ratio: f64,
    attack_decay: f64,
    release_decay: f64,
    makeup_gain: Smoother,
    mix: Smoother,
    bypass: BypassFader,
    gr_db: f64,
    current_gr_db: f32,
    last_patch: CompressorPatch,
    last_pace: Pace,
    has_processed: bool,
}

impl Compressor {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let default = CompressorPatch::default();
        let mut c = Self {
            sample_rate: sr,
            threshold_db: f64::from(default.threshold_db),
            ratio: f64::from(default.ratio),
            attack_decay: one_pole_decay_ms(default.attack_ms, sr),
            release_decay: one_pole_decay_ms(default.release_ms, sr),
            makeup_gain: Smoother::new(db_to_lin(f64::from(default.makeup_db)), GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            gr_db: 0.0,
            current_gr_db: 0.0,
            last_patch: default,
            last_pace: Pace::Glide,
            has_processed: false,
        };
        c.set_parameters(default);
        c
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    pub fn reset(&mut self) {
        self.gr_db = 0.0;
        self.current_gr_db = 0.0;
        self.makeup_gain.snap(self.makeup_gain.target());
        self.mix.snap(self.mix.target());
        self.bypass.reset();
        self.last_pace = Pace::Glide;
        self.has_processed = false;
    }

    /// Current instantaneous gain reduction in dB (`>= 0.0`, zero heap allocation).
    #[inline]
    pub fn gain_reduction_db(&self) -> f32 {
        self.current_gr_db
    }

    /// Snap all continuous parameters immediately to `patch` and mark the compressor as
    /// initialized so a subsequent [`Self::set_parameters_paced`] ramps from `patch`.
    pub fn snap_parameters(&mut self, patch: CompressorPatch) {
        self.apply_parameters(patch, Pace::Glide, true);
    }

    pub fn set_parameters(&mut self, patch: CompressorPatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Update parameters using `pace` for continuous smoothers (`makeup_gain`, `mix`).
    pub fn set_parameters_paced(&mut self, patch: CompressorPatch, pace: Pace) {
        self.apply_parameters(patch, pace, false);
    }

    fn apply_parameters(&mut self, patch: CompressorPatch, pace: Pace, force_snap: bool) {
        let def = CompressorPatch::default();
        let (th_lo, th_hi) = bounds::THRESHOLD_DB.into_inner();
        let (rat_lo, rat_hi) = bounds::RATIO.into_inner();
        let (att_lo, att_hi) = bounds::ATTACK_MS.into_inner();
        let (rel_lo, rel_hi) = bounds::RELEASE_MS.into_inner();
        let (mk_lo, mk_hi) = bounds::MAKEUP_DB.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let threshold_db = sanitize_clamp(
            f64::from(patch.threshold_db),
            f64::from(th_lo),
            f64::from(th_hi),
            f64::from(def.threshold_db),
        );
        let ratio = sanitize_clamp(
            f64::from(patch.ratio),
            f64::from(rat_lo),
            f64::from(rat_hi),
            f64::from(def.ratio),
        );
        let att_ms = sanitize_clamp(patch.attack_ms, att_lo, att_hi, def.attack_ms);
        let rel_ms = sanitize_clamp(patch.release_ms, rel_lo, rel_hi, def.release_ms);
        let makeup_db = sanitize_clamp(
            f64::from(patch.makeup_db),
            f64::from(mk_lo),
            f64::from(mk_hi),
            f64::from(def.makeup_db),
        );
        let mix = sanitize_clamp(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let sanitized = CompressorPatch {
            threshold_db: threshold_db as f32,
            ratio: ratio as f32,
            attack_ms: att_ms,
            release_ms: rel_ms,
            makeup_db: makeup_db as f32,
            mix: mix as f32,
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
        self.threshold_db = threshold_db;
        self.ratio = ratio;
        self.attack_decay = one_pole_decay_ms(att_ms, self.sample_rate);
        self.release_decay = one_pole_decay_ms(rel_ms, self.sample_rate);
        let makeup = db_to_lin(makeup_db);
        if force_snap || !self.has_processed {
            self.makeup_gain.snap(makeup);
            self.mix.snap(mix);
            if force_snap {
                self.has_processed = true;
            }
        } else {
            self.makeup_gain.aim(makeup, pace);
            self.mix.aim(mix, pace);
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        self.makeup_gain.advance_silent(frames);
        self.mix.advance_silent(frames);
        if bypassed {
            self.gr_db = 0.0;
            self.current_gr_db = 0.0;
        }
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
                self.bypass.mark_idle();
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::Active(w) => w,
        };

        let peak = f64::from(dry[0].abs().max(dry[1].abs()));
        let level_db = lin_to_db(peak);
        let target_gr_db = soft_knee_gr_db(
            level_db,
            self.threshold_db,
            self.ratio,
            f64::from(COMPRESSOR_KNEE_DB),
        );
        let coeff = if target_gr_db > self.gr_db {
            self.attack_decay
        } else {
            self.release_decay
        };
        self.gr_db = coeff * self.gr_db + (1.0 - coeff) * target_gr_db;
        if self.gr_db < GR_DB_SILENCE_FLOOR {
            self.gr_db = 0.0;
        }
        self.current_gr_db = if bypassed { 0.0 } else { self.gr_db as f32 };

        let makeup = self.makeup_gain.next();
        let wet_mix = self.mix.next();
        let gain = if self.gr_db <= 0.0 {
            makeup
        } else {
            db_to_lin(-self.gr_db) * makeup
        };
        let dry64 = [f64::from(dry[0]), f64::from(dry[1])];
        let wet = [dry64[0] * gain, dry64[1] * gain];
        let out = mix_stereo(dry64, wet, wet_mix * bypass_w);
        [out[0] as f32, out[1] as f32]
    }
}

#[inline]
fn process_dynamics_block_with_gr<E: crate::effect::StereoEffect>(
    effect: &mut E,
    buf: &mut [[f32; 2]],
    bypassed: bool,
    gr_out: &mut [f32],
) -> bool {
    if bypassed {
        effect.process_block(buf, true);
        for gr in gr_out.iter_mut().take(buf.len()) {
            *gr = 0.0;
        }
        return true;
    }
    for (idx, frame) in buf.iter_mut().enumerate() {
        *frame = effect.process(*frame, false);
        if let Some(slot) = gr_out.get_mut(idx) {
            *slot = effect.gain_reduction_db().unwrap_or(0.0);
        }
    }
    true
}

impl crate::effect::StereoEffect for Compressor {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Compressor::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
    }

    #[inline]
    fn process_block_with_gr(
        &mut self,
        buf: &mut [[f32; 2]],
        bypassed: bool,
        gr_out: &mut [f32],
    ) -> bool {
        process_dynamics_block_with_gr(self, buf, bypassed, gr_out)
    }

    #[inline]
    fn reset(&mut self) {
        Compressor::reset(self);
    }

    #[inline]
    fn gain_reduction_db(&self) -> Option<f32> {
        Some(Compressor::gain_reduction_db(self))
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.bypass.is_settled_for(bypassed) && self.gr_db == 0.0 && self.current_gr_db == 0.0
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Compressor::advance_silent_frames(self, frames, bypassed);
    }
}

/// Stereo-linked lookahead brickwall peak limiter (`1.5 ms` lookahead) with
/// O(1) sliding-window peak deque, dB-domain gain reduction smoothing, smoothed
/// `ceiling_db` / `drive` / `mix`, and continuous lookahead advance across
/// bypass. Heap-allocated once in `new`; zero RT allocations.
pub struct Limiter {
    sample_rate: f64,
    lookahead: usize,
    delay_buf: Box<[[f32; 2]]>,
    write_idx: usize,
    deque: Box<[(u64, f64)]>,
    deque_head: usize,
    deque_tail: usize,
    sample_index: u64,
    ceiling_db: Smoother,
    drive_db: Smoother,
    mix: Smoother,
    bypass: BypassFader,
    cached_ceiling_db_bits: u64,
    cached_ceiling_lin: f64,
    cached_drive_db_bits: u64,
    cached_drive_lin: f64,
    attack_decay: f64,
    release_decay: f64,
    gr_db: f64,
    current_gr_db: f32,
    last_patch: LimiterPatch,
    last_pace: Pace,
    tail_silent_frames: u32,
    tail_quiet: bool,
    has_processed: bool,
}

impl Limiter {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let lookahead = limiter_lookahead_frames(sr);
        let deque_cap = lookahead + 2;
        // Reach 99% of target GR across the exact lookahead duration before the peak arrives.
        let attack_decay = (-LN_100 / lookahead as f64).exp();
        let default = LimiterPatch::default();
        let init_ceil = f64::from(default.ceiling_db);
        let init_drive = f64::from(default.input_drive_db);
        let mut lim = Self {
            sample_rate: sr,
            lookahead,
            delay_buf: vec![[0.0; 2]; lookahead].into_boxed_slice(),
            write_idx: 0,
            deque: vec![(0, 0.0); deque_cap].into_boxed_slice(),
            deque_head: 0,
            deque_tail: 0,
            sample_index: 0,
            ceiling_db: Smoother::new(init_ceil, GLIDE_MS, sr),
            drive_db: Smoother::new(init_drive, GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            cached_ceiling_db_bits: init_ceil.to_bits(),
            cached_ceiling_lin: db_to_lin(init_ceil),
            cached_drive_db_bits: init_drive.to_bits(),
            cached_drive_lin: db_to_lin(init_drive),
            attack_decay,
            release_decay: one_pole_decay_ms(default.release_ms, sr),
            gr_db: 0.0,
            current_gr_db: 0.0,
            last_patch: default,
            last_pace: Pace::Glide,
            tail_silent_frames: 0,
            tail_quiet: true,
            has_processed: false,
        };
        lim.set_parameters(default);
        lim
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    pub fn reset(&mut self) {
        self.delay_buf.fill([0.0; 2]);
        self.write_idx = 0;
        self.deque_head = 0;
        self.deque_tail = 0;
        self.sample_index = 0;
        self.gr_db = 0.0;
        self.current_gr_db = 0.0;
        self.ceiling_db.snap(self.ceiling_db.target());
        self.drive_db.snap(self.drive_db.target());
        self.mix.snap(self.mix.target());
        self.bypass.reset();
        self.tail_silent_frames = 0;
        self.tail_quiet = true;
        self.last_pace = Pace::Glide;
        self.has_processed = false;
    }

    #[inline]
    fn observe_tail_silence(&mut self, dry_in: [f32; 2]) {
        let floor = f32::of(TAIL_SILENCE_FLOOR);
        if dry_in[0].abs() >= floor || dry_in[1].abs() >= floor {
            self.tail_quiet = false;
            self.tail_silent_frames = 0;
        } else if !self.tail_quiet && self.gr_db == 0.0 && self.current_gr_db == 0.0 {
            self.tail_silent_frames = self.tail_silent_frames.saturating_add(1);
            if self.tail_silent_frames >= self.lookahead as u32 {
                self.deque_head = 0;
                self.deque_tail = 0;
                self.tail_quiet = true;
                self.tail_silent_frames = 0;
            }
        } else if !self.tail_quiet {
            self.tail_silent_frames = 0;
        }
    }

    /// Lookahead latency in sample frames (constant across active & bypassed states for PDC).
    #[inline]
    pub fn latency_frames(&self) -> usize {
        self.lookahead
    }

    /// Current instantaneous gain reduction in dB (`>= 0.0`, zero heap allocation).
    #[inline]
    pub fn gain_reduction_db(&self) -> f32 {
        self.current_gr_db
    }

    /// Snap all continuous parameters immediately to `patch` and mark the limiter as
    /// initialized so a subsequent [`Self::set_parameters_paced`] ramps from `patch`.
    pub fn snap_parameters(&mut self, patch: LimiterPatch) {
        self.apply_parameters(patch, Pace::Glide, true);
    }

    pub fn set_parameters(&mut self, patch: LimiterPatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Update parameters using `pace` for continuous smoothers (`ceiling_db`, `drive_db`,
    /// `mix`).
    pub fn set_parameters_paced(&mut self, patch: LimiterPatch, pace: Pace) {
        self.apply_parameters(patch, pace, false);
    }

    fn apply_parameters(&mut self, patch: LimiterPatch, pace: Pace, force_snap: bool) {
        let def = LimiterPatch::default();
        let (ceil_lo, ceil_hi) = bounds::CEILING_DB.into_inner();
        let (drv_lo, drv_hi) = bounds::INPUT_DRIVE_DB.into_inner();
        let (rel_lo, rel_hi) = bounds::RELEASE_MS.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let ceil = sanitize_clamp(
            f64::from(patch.ceiling_db),
            f64::from(ceil_lo),
            f64::from(ceil_hi),
            f64::from(def.ceiling_db),
        );
        let drive = sanitize_clamp(
            f64::from(patch.input_drive_db),
            f64::from(drv_lo),
            f64::from(drv_hi),
            f64::from(def.input_drive_db),
        );
        let rel_ms = sanitize_clamp(patch.release_ms, rel_lo, rel_hi, def.release_ms);
        let mix = sanitize_clamp(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let sanitized = LimiterPatch {
            ceiling_db: ceil as f32,
            input_drive_db: drive as f32,
            release_ms: rel_ms,
            mix: mix as f32,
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
        self.release_decay = one_pole_decay_ms(rel_ms, self.sample_rate);
        if force_snap || !self.has_processed {
            self.ceiling_db.snap(ceil);
            self.drive_db.snap(drive);
            self.mix.snap(mix);
            if force_snap {
                self.has_processed = true;
            }
        } else {
            self.ceiling_db.aim(ceil, pace);
            self.drive_db.aim(drive, pace);
            self.mix.aim(mix, pace);
        }
    }

    #[inline]
    fn push_window_peak(&mut self, peak: f64) -> f64 {
        let cap = self.deque.len();
        if cap == 0 {
            return peak;
        }
        let idx = self.sample_index;
        let max_age = self.lookahead as u64;
        while self.deque_head != self.deque_tail
            && self
                .deque
                .get(self.deque_head)
                .is_some_and(|&(sample, _)| idx.saturating_sub(sample) > max_age)
        {
            let next = self.deque_head + 1;
            self.deque_head = if next >= cap { 0 } else { next };
        }
        while self.deque_head != self.deque_tail {
            let prev = if self.deque_tail == 0 {
                cap - 1
            } else {
                self.deque_tail - 1
            };
            if self.deque.get(prev).is_some_and(|&(_, val)| val <= peak) {
                self.deque_tail = prev;
            } else {
                break;
            }
        }
        if let Some(slot) = self.deque.get_mut(self.deque_tail) {
            *slot = (idx, peak);
        }
        let next_tail = self.deque_tail + 1;
        self.deque_tail = if next_tail >= cap { 0 } else { next_tail };
        self.sample_index = idx.wrapping_add(1);
        self.deque
            .get(self.deque_head)
            .map_or(peak, |&(_, val)| val)
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        self.ceiling_db.advance_silent(frames);
        let ceiling_db = self.ceiling_db.current();
        let ceiling_bits = ceiling_db.to_bits();
        if ceiling_bits != self.cached_ceiling_db_bits {
            self.cached_ceiling_db_bits = ceiling_bits;
            self.cached_ceiling_lin = db_to_lin(ceiling_db);
        }
        self.drive_db.advance_silent(frames);
        let drive_db = self.drive_db.current();
        let drive_bits = drive_db.to_bits();
        if drive_bits != self.cached_drive_db_bits {
            self.cached_drive_db_bits = drive_bits;
            self.cached_drive_lin = db_to_lin(drive_db);
        }
        self.mix.advance_silent(frames);
        if bypassed {
            self.gr_db = 0.0;
            self.current_gr_db = 0.0;
        }
    }

    /// Process one stereo frame.
    ///
    /// While `bypassed == true`, `delay_buf` continues to advance with live dry audio so
    /// lookahead latency stays constant for PDC with zero stale audio bursts on un-bypass;
    /// once the bypass crossfade settles, the peak deque resets and skips per-sample work.
    pub fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        self.has_processed = true;
        let dry_in = sanitize_frame(input);
        let delayed_dry = if let Some(slot) = self.delay_buf.get_mut(self.write_idx) {
            std::mem::replace(slot, dry_in)
        } else {
            dry_in
        };
        self.write_idx += 1;
        if self.write_idx >= self.lookahead {
            self.write_idx = 0;
        }

        let bypass_w = match self.bypass.step(bypassed) {
            BypassStep::Idle => {
                self.advance_silent_frames(1, true);
                self.observe_tail_silence(dry_in);
                return delayed_dry;
            }
            BypassStep::SettledBypass => {
                self.deque_head = 0;
                self.deque_tail = 0;
                self.bypass.mark_idle();
                self.advance_silent_frames(1, true);
                self.observe_tail_silence(dry_in);
                return delayed_dry;
            }
            BypassStep::Active(w) => w,
        };

        let ceiling_db = self.ceiling_db.next();
        let ceiling_bits = ceiling_db.to_bits();
        if ceiling_bits != self.cached_ceiling_db_bits {
            self.cached_ceiling_db_bits = ceiling_bits;
            self.cached_ceiling_lin = db_to_lin(ceiling_db);
        }
        let ceiling_lin = self.cached_ceiling_lin;

        let drive_db = self.drive_db.next();
        let drive_bits = drive_db.to_bits();
        if drive_bits != self.cached_drive_db_bits {
            self.cached_drive_db_bits = drive_bits;
            self.cached_drive_lin = db_to_lin(drive_db);
        }
        let drive_lin = self.cached_drive_lin;
        let mix = self.mix.next();

        let in_peak = if bypassed {
            0.0
        } else {
            f64::from(dry_in[0].abs().max(dry_in[1].abs())) * drive_lin
        };
        let window_peak = self.push_window_peak(in_peak);
        let window_db = lin_to_db(window_peak);
        let target_gr_db = soft_knee_gr_db(
            window_db,
            ceiling_db,
            f64::INFINITY,
            f64::from(LIMITER_KNEE_DB),
        );

        // Smooth gain reduction in the dB domain (eliminating linear-space release pumping).
        let coeff = if target_gr_db > self.gr_db {
            self.attack_decay
        } else {
            self.release_decay
        };
        self.gr_db = coeff * self.gr_db + (1.0 - coeff) * target_gr_db;

        let del_l = f64::from(delayed_dry[0]) * drive_lin;
        let del_r = f64::from(delayed_dry[1]) * drive_lin;
        let delayed_peak = del_l.abs().max(del_r.abs());
        if delayed_peak > ceiling_lin {
            let req_gr_db = (lin_to_db(delayed_peak) - ceiling_db).max(0.0);
            if req_gr_db > self.gr_db {
                self.gr_db = req_gr_db;
            }
        }
        if self.gr_db < GR_DB_SILENCE_FLOOR {
            self.gr_db = 0.0;
        }
        self.current_gr_db = if bypassed { 0.0 } else { self.gr_db as f32 };

        let gain = if self.gr_db <= 0.0 {
            1.0
        } else {
            db_to_lin(-self.gr_db)
        };
        let wet_l = (del_l * gain).clamp(-ceiling_lin, ceiling_lin);
        let wet_r = (del_r * gain).clamp(-ceiling_lin, ceiling_lin);

        let out = mix_stereo(
            [f64::from(delayed_dry[0]), f64::from(delayed_dry[1])],
            [wet_l, wet_r],
            mix * bypass_w,
        );
        self.observe_tail_silence(dry_in);
        [out[0] as f32, out[1] as f32]
    }
}

impl crate::effect::StereoEffect for Limiter {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Limiter::process(self, input, bypassed)
    }

    #[inline]
    fn process_block(&mut self, buf: &mut [[f32; 2]], bypassed: bool) {
        if buf.is_empty() {
            return;
        }
        self.has_processed = true;
        if self.bypass.check_idle_bypass(bypassed) {
            self.advance_silent_frames(buf.len(), true);
            let lookahead = self.lookahead;
            let mut w = self.write_idx;
            for frame in buf.iter_mut() {
                let dry_in = sanitize_frame(*frame);
                let delayed_dry = if let Some(slot) = self.delay_buf.get_mut(w) {
                    std::mem::replace(slot, dry_in)
                } else {
                    dry_in
                };
                w += 1;
                if w >= lookahead {
                    w = 0;
                }
                *frame = delayed_dry;
                self.observe_tail_silence(dry_in);
            }
            self.write_idx = w;
            return;
        }
        for frame in buf.iter_mut() {
            *frame = Limiter::process(self, *frame, bypassed);
        }
    }

    #[inline]
    fn process_block_with_gr(
        &mut self,
        buf: &mut [[f32; 2]],
        bypassed: bool,
        gr_out: &mut [f32],
    ) -> bool {
        process_dynamics_block_with_gr(self, buf, bypassed, gr_out)
    }

    #[inline]
    fn reset(&mut self) {
        Limiter::reset(self);
    }

    #[inline]
    fn latency_frames(&self) -> usize {
        Limiter::latency_frames(self)
    }

    #[inline]
    fn gain_reduction_db(&self) -> Option<f32> {
        Some(Limiter::gain_reduction_db(self))
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.tail_quiet
            && self.gr_db == 0.0
            && self.current_gr_db == 0.0
            && self.bypass.is_settled_for(bypassed)
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Limiter::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// The gain reduction of a soft knee as Giannoulis, Massberg and Reiss give it
    /// ("Digital Dynamic Range Compressor Design", JAES 2012), worked out here in its
    /// own terms: the line through the threshold at slope `1 - 1/ratio`, met by a
    /// parabola over the knee.
    fn textbook_gr_db(input: f64, threshold: f64, ratio: f64, knee: f64) -> f64 {
        let over = input - threshold;
        let slope = 1.0 - 1.0 / ratio;
        if 2.0 * over < -knee {
            0.0
        } else if 2.0 * over > knee {
            slope * over
        } else {
            slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
        }
    }

    #[test]
    fn a_soft_knee_reduces_as_the_textbook_knee_does_at_either_width() {
        for ratio in [1.0, 1.5, 2.0, 4.0, 8.0, 20.0] {
            for knee in [2.0, 6.0, 12.0] {
                for i in -80..=80 {
                    let input = -20.0 + f64::from(i) * 0.125;
                    let law = textbook_gr_db(input, -20.0, ratio, knee);
                    let wide = soft_knee_gr_db(input, -20.0, ratio, knee);
                    assert!(
                        (wide - law).abs() <= 1e-12 * law.abs().max(1.0),
                        "{ratio}:1, {knee} dB knee, {input} dB: {wide} against {law}"
                    );
                    let narrow = soft_knee_gr_db(input as f32, -20.0, ratio as f32, knee as f32);
                    assert!(
                        (f64::from(narrow) - law).abs() <= 1e-5 * law.abs().max(1.0),
                        "{ratio}:1, {knee} dB knee, {input} dB: {narrow} against {law}"
                    );
                }
            }
        }
        // A hard knee is the line alone, at either width.
        assert_eq!(soft_knee_gr_db(-10.0_f64, -20.0, 4.0, 0.0), 7.5);
        assert_eq!(soft_knee_gr_db(-10.0_f32, -20.0, 4.0, 0.0), 7.5);
        assert_eq!(soft_knee_gr_db(-30.0_f64, -20.0, 4.0, 0.0), 0.0);
        // A ratio with no end limits: everything over the threshold comes off.
        assert_eq!(soft_knee_gr_db(-10.0_f32, -20.0, f32::INFINITY, 0.0), 10.0);
        assert_eq!(soft_knee_gr_db(-10.0_f64, -20.0, f64::INFINITY, 0.0), 10.0);
    }

    #[test]
    fn a_ratio_at_or_under_unity_with_no_end_below_or_no_number_compresses_nothing() {
        for ratio in [1.0, 0.5, 0.0, -2.0, f64::NEG_INFINITY, f64::NAN] {
            for knee in [0.0, 6.0] {
                assert_eq!(
                    soft_knee_gr_db(-10.0_f64, -20.0, ratio, knee),
                    0.0,
                    "{ratio}"
                );
                let narrow = soft_knee_gr_db(-10.0_f32, -20.0, ratio as f32, knee as f32);
                assert_eq!(narrow, 0.0, "{ratio}");
            }
        }
    }

    #[test]
    fn a_knee_under_nothing_with_no_end_or_no_number_is_hard() {
        for input in [-30.0, -21.0, -20.0, -19.0, -10.0] {
            let hard = soft_knee_gr_db(input, -20.0_f64, 4.0, 0.0);
            for knee in [-6.0, f64::NEG_INFINITY, f64::INFINITY, f64::NAN] {
                assert_eq!(soft_knee_gr_db(input, -20.0, 4.0, knee), hard, "{knee}");
            }
        }
        // A knee of a millionth of a decibel or less is hard; one wider bends at the
        // threshold, at either width.
        assert_eq!(soft_knee_gr_db(-20.0_f64, -20.0, 4.0, 1e-6), 0.0);
        assert_eq!(soft_knee_gr_db(-20.0_f32, -20.0, 4.0, 1e-6), 0.0);
        assert!(soft_knee_gr_db(-20.0_f64, -20.0, 4.0, 2e-6) > 0.0);
        assert!(soft_knee_gr_db(-20.0_f32, -20.0, 4.0, 2e-6) > 0.0);
    }

    #[test]
    fn a_soft_knee_meets_the_line_at_its_upper_edge_and_nothing_at_its_lower() {
        let (ratio, knee) = (4.0_f64, 6.0);
        let slope = 1.0 - 1.0 / ratio;
        for inside in [1e-9, 1e-6, 1e-3] {
            let upper = soft_knee_gr_db(-20.0 + 3.0 - inside, -20.0, ratio, knee);
            assert!(
                (upper - slope * 3.0).abs() < 2.0 * inside,
                "{inside}: {upper}"
            );
            let lower = soft_knee_gr_db(-20.0 - 3.0 + inside, -20.0, ratio, knee);
            assert!(lower.abs() < inside, "{inside}: {lower}");
        }
    }

    /// The frames in four milliseconds at 48 kHz: one time constant of a glide.
    const GLIDE_FRAMES: usize = 192;

    /// What is heard, as a share of a steady level, once a dynamics processor set to
    /// `first` and settled is set to `then` and has run a glide's time constant.
    fn heard_after_a_step<P: Copy>(
        mut effect: impl FnMut(Option<P>, f32) -> f32,
        first: P,
        then: P,
        level: f32,
    ) -> f64 {
        effect(Some(first), level);
        for _ in 0..4_800 {
            effect(None, level);
        }
        effect(Some(then), level);
        let mut out = 0.0;
        for _ in 1..GLIDE_FRAMES {
            out = effect(None, level);
        }
        f64::from(out) / f64::from(level)
    }

    /// How much of the way from where `first` puts what is heard to where `then` does
    /// is left after a glide's time constant, as `measure` reads what is heard.
    fn left_of_the_way<P: Copy>(
        build: impl Fn() -> Box<dyn FnMut(Option<P>, f32) -> f32>,
        first: P,
        then: P,
        level: f32,
        measure: impl Fn(f64) -> f64,
    ) -> f64 {
        let start = measure(heard_after_a_step(build(), first, first, level));
        let end = measure(heard_after_a_step(build(), then, then, level));
        let at = measure(heard_after_a_step(build(), first, then, level));
        (at - end) / (start - end)
    }

    fn compressor() -> Box<dyn FnMut(Option<CompressorPatch>, f32) -> f32> {
        let mut compressor = Compressor::new(48_000.0);
        Box::new(move |patch, level| {
            if let Some(patch) = patch {
                compressor.set_parameters(patch);
            }
            compressor.process([level; 2], false)[0]
        })
    }

    fn limiter() -> Box<dyn FnMut(Option<LimiterPatch>, f32) -> f32> {
        let mut limiter = Limiter::new(48_000.0);
        Box::new(move |patch, level| {
            if let Some(patch) = patch {
                limiter.set_parameters(patch);
            }
            limiter.process([level; 2], false)[0]
        })
    }

    fn decibels(share: f64) -> f64 {
        20.0 * share.log10()
    }

    #[test]
    fn a_compressors_makeup_and_mix_glide_in_the_one_glide_time() {
        // A level far under the threshold, so nothing is compressed: what is heard is
        // the level, made up and mixed with itself.
        let quiet = CompressorPatch {
            threshold_db: 0.0,
            makeup_db: 0.0,
            mix: 1.0,
            ..CompressorPatch::default()
        };
        let made_up = CompressorPatch {
            makeup_db: 12.0,
            ..quiet
        };
        let left = left_of_the_way(compressor, quiet, made_up, 0.01, |share| share);
        assert!((left - (-1.0_f64).exp()).abs() < 1e-3, "makeup: {left}");

        let mixed = |mix| CompressorPatch { mix, ..made_up };
        let left = left_of_the_way(compressor, mixed(0.2), mixed(0.8), 0.01, |share| share);
        assert!((left - (-1.0_f64).exp()).abs() < 1e-3, "mix: {left}");
    }

    #[test]
    fn a_limiters_drive_ceiling_and_mix_glide_in_the_one_glide_time() {
        // Under the ceiling, what is heard is the level driven, and mixed with itself.
        let open = LimiterPatch {
            ceiling_db: -0.1,
            input_drive_db: 0.0,
            mix: 1.0,
            ..LimiterPatch::default()
        };
        let driven = LimiterPatch {
            input_drive_db: 12.0,
            ..open
        };
        let left = left_of_the_way(limiter, open, driven, 0.01, decibels);
        assert!((left - (-1.0_f64).exp()).abs() < 1e-3, "drive: {left}");

        let mixed = |mix| LimiterPatch { mix, ..driven };
        let left = left_of_the_way(limiter, mixed(0.2), mixed(0.8), 0.01, |share| share);
        assert!((left - (-1.0_f64).exp()).abs() < 1e-3, "mix: {left}");

        // Over it, what is heard is the ceiling, wherever it has got to on its way down.
        let ceiling = |ceiling_db| LimiterPatch { ceiling_db, ..open };
        let left = left_of_the_way(limiter, ceiling(-3.0), ceiling(-12.0), 1.0, decibels);
        assert!((left - (-1.0_f64).exp()).abs() < 1e-3, "ceiling: {left}");
    }

    #[test]
    fn compressor_ac_sine_matches_soft_knee_without_startup_delay() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let mut c = Compressor::new(sr);
            let patch = CompressorPatch {
                threshold_db: -20.0,
                ratio: 8.0,
                attack_ms: 2.0,
                release_ms: 80.0,
                makeup_db: 0.0,
                mix: 1.0,
            };
            c.set_parameters(patch);

            // Sample 1 on a 0 dBFS transient must begin reducing gain IMMEDIATELY (zero -120 dB startup lag!).
            let _ = c.process([1.0, 1.0], false);
            assert!(
                c.gain_reduction_db() > 0.05,
                "sr={sr}: expected immediate attack on sample 1, got {} dB",
                c.gain_reduction_db()
            );

            // AC 1 kHz sine at 0 dBFS peak should track theoretical soft-knee GR (~17.5 dB) closely!
            c.reset();
            let expected_gr = soft_knee_gr_db(0.0, -20.0, 8.0, COMPRESSOR_KNEE_DB);
            assert!((expected_gr - 17.5).abs() < 1e-4);
            let frames = (sr * 0.15) as usize;
            for i in 0..frames {
                let s = (TAU * 1_000.0 * i as f64 / sr).sin() as f32;
                let _ = c.process([s, s], false);
            }
            let ac_gr = c.gain_reduction_db();
            assert!(
                (ac_gr - expected_gr).abs() < 1.5,
                "sr={sr}: AC sine GR={ac_gr:.2} dB vs theoretical {expected_gr:.2} dB"
            );

            // Bypass crossfades click-free over ~1.5 ms and settles to exact dry + 0.0 dB GR.
            let first_bypass = c.process([0.75, -0.5], true);
            assert!(
                first_bypass[0] < 0.70 && first_bypass[0] > 0.05,
                "sr={sr}: expected smooth bypass fade-out on frame 1, got {first_bypass:?}"
            );
            assert!(!c.is_idle());
            let fade_frames = (sr * 0.025) as usize;
            let mut prev_l = first_bypass[0];
            for _ in 0..fade_frames {
                let y = c.process([0.75, -0.5], true);
                assert!(y[0].is_finite() && y[1].is_finite());
                assert!(
                    (y[0] - prev_l).abs() < 0.05,
                    "sr={sr}: bypass fade step too large: prev={prev_l}, next={}",
                    y[0]
                );
                prev_l = y[0];
            }
            assert!(c.is_idle(), "sr={sr}: bypassed compressor must idle");
            assert_eq!(c.process([0.75, -0.5], true), [0.75, -0.5]);
            assert_eq!(c.gain_reduction_db(), 0.0);
        }
    }

    #[test]
    fn limiter_enforces_brickwall_ceiling_and_flushes_cleanly_across_bypass() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let mut lim = Limiter::new(sr);
            let ceiling_db = -3.0_f32;
            let ceiling_lin = crate::level::db_to_lin(ceiling_db);
            lim.set_parameters(LimiterPatch {
                ceiling_db,
                input_drive_db: 12.0,
                release_ms: 60.0,
                mix: 1.0,
            });
            assert_eq!(lim.latency_frames(), limiter_lookahead_frames(sr));

            let mut max_out = 0.0_f32;
            let mut max_gr = 0.0_f32;
            let frames = (sr * 0.1) as usize;
            for i in 0..frames {
                let x = if i == 100 {
                    1.0_f32
                } else {
                    (TAU * 440.0 * i as f64 / sr).sin() as f32 * 0.9
                };
                let y = lim.process([x, -x * 0.8], false);
                assert!(y[0].is_finite() && y[1].is_finite());
                max_out = max_out.max(y[0].abs()).max(y[1].abs());
                max_gr = max_gr.max(lim.gain_reduction_db());
            }
            assert!(
                max_out <= ceiling_lin + 1e-3,
                "sr={sr}: peak={max_out} > ceiling={ceiling_lin}"
            );
            assert!(max_gr > 10.0, "sr={sr}: max_gr={max_gr}");

            // Bypass with silence for >= 3× lookahead + fade time advances delay_buf and expires old peaks.
            let flush_frames = lim.latency_frames() * 4 + (sr * 0.02) as usize;
            for _ in 0..flush_frames {
                let _ = lim.process([0.0, 0.0], true);
            }
            assert_eq!(lim.gain_reduction_db(), 0.0);

            // Un-bypassing with silence must produce ZERO stale audio burst!
            for _ in 0..(lim.latency_frames() * 2) {
                let y = lim.process([0.0, 0.0], false);
                assert!(
                    y[0].abs() < 1e-6 && y[1].abs() < 1e-6,
                    "sr={sr}: stale audio burst on un-bypass: {y:?}"
                );
            }
        }
    }

    #[test]
    fn limiter_bypass_idles_preserving_pdc_and_dynamics_sanitize_nan_params() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut lim = Limiter::new(sr);
            let lookahead = lim.latency_frames();
            lim.set_parameters(LimiterPatch {
                ceiling_db: -6.0,
                input_drive_db: 12.0,
                release_ms: 40.0,
                mix: 1.0,
            });
            for _ in 0..(lookahead * 2) {
                let _ = lim.process([0.9, -0.9], false);
            }
            assert!(!lim.is_idle());

            // Bypass until fade settles -> limiter enters idle while preserving exact lookahead PDC.
            let flush = lookahead * 2 + (sr * 0.03) as usize;
            for _ in 0..flush {
                let _ = lim.process([0.0, 0.0], true);
            }
            assert!(lim.is_idle(), "sr={sr}: bypassed limiter must idle");
            assert_eq!(lim.gain_reduction_db(), 0.0);

            // Inject a dry impulse while idle-bypassed: must emerge at exact `lookahead` delay.
            let mut emerged_at = None;
            for i in 0..=(lookahead + 4) {
                let x = if i == 0 { [0.75, -0.5] } else { [0.0, 0.0] };
                let y = lim.process(x, true);
                assert!(lim.is_idle());
                if y[0].abs() > 0.5 {
                    emerged_at = Some((i, y));
                }
            }
            assert_eq!(
                emerged_at,
                Some((lookahead, [0.75, -0.5])),
                "sr={sr}: idle-bypassed limiter must preserve exact lookahead PDC"
            );

            // NaN parameter patches sanitize cleanly for both Compressor and Limiter.
            lim.set_parameters(LimiterPatch {
                ceiling_db: f32::NAN,
                input_drive_db: f32::NAN,
                release_ms: f32::NAN,
                mix: f32::NAN,
            });
            let y_lim = lim.process([0.5, -0.5], false);
            assert!(y_lim[0].is_finite() && y_lim[1].is_finite());

            let mut comp = Compressor::new(sr);
            comp.set_parameters(CompressorPatch {
                threshold_db: f32::NAN,
                ratio: f32::NAN,
                attack_ms: f32::NAN,
                release_ms: f32::NAN,
                makeup_db: f32::NAN,
                mix: f32::NAN,
            });
            let y_comp = comp.process([0.5, -0.5], false);
            assert!(y_comp[0].is_finite() && y_comp[1].is_finite());
        }
    }

    #[test]
    fn compressor_bypass_crossfades_click_free_and_idles_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut comp = Compressor::new(sr);
            assert!(comp.is_idle());
            // Initial bypass while idle passes dry untouched and stays idle.
            assert_eq!(comp.process([0.6, -0.4], true), [0.6, -0.4]);
            assert!(comp.is_idle());

            let patch = CompressorPatch {
                threshold_db: -24.0,
                ratio: 10.0,
                attack_ms: 1.0,
                release_ms: 120.0,
                makeup_db: 0.0,
                mix: 1.0,
            };
            comp.set_parameters(patch);

            // Engage strong steady-state compression.
            let drive_frames = (sr * 0.05) as usize;
            let mut last_active = [0.0_f32; 2];
            for _ in 0..drive_frames {
                last_active = comp.process([0.8, -0.6], false);
            }
            assert!(!comp.is_idle());
            assert!(
                comp.gain_reduction_db() > 14.0,
                "sr={sr}: expected strong GR, got {}",
                comp.gain_reduction_db()
            );
            assert!(last_active[0] < 0.2);

            // Toggle bypass: output must fade smoothly over ~1.5 ms without a click and reach idle.
            let tau_frames = (0.0015 * sr).round() as usize;
            let mut prev = last_active;
            let mut max_step = 0.0_f32;
            let mut at_tau = [0.0_f32; 2];
            let settle_frames = (0.03 * sr) as usize;
            for i in 0..settle_frames {
                let y = comp.process([0.8, -0.6], true);
                assert!(y[0].is_finite() && y[1].is_finite());
                max_step = max_step
                    .max((y[0] - prev[0]).abs())
                    .max((y[1] - prev[1]).abs());
                if i + 1 == tau_frames {
                    at_tau = y;
                }
                prev = y;
            }
            assert!(
                max_step < 0.02,
                "sr={sr}: bypass crossfade clicked with max_step={max_step}"
            );
            // At t = tau (1.5 ms), wet weight is ~1/e so output sits well between compressed and dry.
            assert!(
                at_tau[0] > 0.35 && at_tau[0] < 0.70,
                "sr={sr}: unexpected output at 1.5 ms fade tau: {at_tau:?}"
            );
            assert!(comp.is_idle(), "sr={sr}: compressor must idle after bypass");
            assert_eq!(comp.gain_reduction_db(), 0.0);
            assert_eq!(comp.process([0.8, -0.6], true), [0.8, -0.6]);

            // Un-bypassing after idle starts cleanly from 0.0 dB GR with smooth fade-in.
            let resume = comp.process([0.2, -0.2], false);
            assert!(resume[0].is_finite() && (resume[0] - 0.2).abs() < 0.02);
            assert!(!comp.is_idle());
        }
    }
}
