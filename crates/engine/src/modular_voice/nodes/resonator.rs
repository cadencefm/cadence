//! A resonator: a bank of ringing modes that the voice keeps for it and it sets as its
//! pitch and settings move.

use super::{
    resolve_tracked_pitch_hz, NodeInputs, ProcessCtx, TrackedPitch, TriggerCtx, TriggerState,
    VoiceModule,
};
use cadence_dsp::math::{sanitize_clamp_f32, smooth_step_f32, LogSmoother, NYQUIST_SAFE_RATIO};
use cadence_dsp::resonator::{
    ModalResonator, ResonatorMode, RESONATOR_MAX_DECAY_MS, RESONATOR_MAX_HZ,
    RESONATOR_MIN_DECAY_MS, RESONATOR_MIN_HZ,
};
use cadence_sound::instrument::{ResonatorModule, MAX_RESONATORS_PER_ZONE};

/// What a bank was last set to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Applied {
    mode: ResonatorMode,
    f0_hz: f64,
    structure: f32,
    decay_ms: f32,
    brightness: f32,
    position: f32,
}

impl Applied {
    /// Whether `wanted` is far enough from this to be worth setting the bank again.
    #[inline]
    fn is_stale_for(&self, wanted: &Self) -> bool {
        self.mode != wanted.mode
            || (wanted.f0_hz - self.f0_hz).abs() > (self.f0_hz * 1e-4).max(0.01)
            || (wanted.structure - self.structure).abs() > 1e-4
            || (wanted.decay_ms - self.decay_ms).abs() > (self.decay_ms * 1e-4).max(0.01)
            || (wanted.brightness - self.brightness).abs() > 1e-4
            || (wanted.position - self.position).abs() > 1e-4
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct ResonatorNode {
    current: ResonatorModule,
    target: ResonatorModule,
    bank_idx: u8,
    fixed_hz: LogSmoother,
    decay: LogSmoother,
    has_cv: bool,
    /// What its bank is set to, or nothing while the bank is to be set whatever it holds.
    applied: Option<Applied>,
}

impl ResonatorNode {
    #[inline]
    pub(super) fn new(params: ResonatorModule) -> Self {
        Self {
            current: params,
            target: params,
            bank_idx: 0,
            fixed_hz: LogSmoother::new(f64::from(params.fixed_hz), 20.0),
            decay: LogSmoother::new_clamped(
                f64::from(params.decay_ms),
                f64::from(RESONATOR_MIN_DECAY_MS),
                f64::from(RESONATOR_MAX_DECAY_MS),
            ),
            has_cv: false,
            applied: None,
        }
    }

    /// The longer of the decay it rings with now and the decay it is moving to, in
    /// milliseconds: how long its tail may need.
    #[inline]
    pub(in crate::modular_voice) fn max_tail_decay_ms(&self) -> f64 {
        self.decay.current().max(self.decay.target())
    }
}

impl VoiceModule for ResonatorNode {
    type Settings = ResonatorModule;

    #[inline]
    fn target(&mut self) -> &mut ResonatorModule {
        &mut self.target
    }

    #[inline]
    fn sync_target_logs(&mut self) {
        self.fixed_hz.set_target(f64::from(self.target.fixed_hz));
        self.decay.set_target(f64::from(self.target.decay_ms));
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>) {
        let res = self.target;
        if ctx.eff_legato {
            self.current.mode = res.mode;
            self.current.pitch_tracking = res.pitch_tracking;
        } else {
            self.current = res;
        }

        if ctx.eff_retarget {
            let bidx = usize::from(self.bank_idx);
            state.next_res_bank = state.next_res_bank.max(bidx + 1);
            if let Some(bank) = state.resonator_banks.get_mut(bidx) {
                if bank.set_sample_rate(ctx.sample_rate) {
                    self.applied = None;
                }
            }
            self.has_cv = ctx.has_cv;
            self.fixed_hz.set_target(f64::from(res.fixed_hz));
            self.decay.set_target(f64::from(res.decay_ms));
            if !ctx.eff_legato {
                self.fixed_hz.snap_to_target();
                self.decay.snap_to_target();
                self.applied = None;
            }
            return;
        }

        let bank_idx = state
            .next_res_bank
            .min(MAX_RESONATORS_PER_ZONE.saturating_sub(1));
        state.next_res_bank += 1;
        if let Some(bank) = state.resonator_banks.get_mut(bank_idx) {
            bank.reset(ctx.sample_rate);
        }
        self.bank_idx = bank_idx as u8;
        self.fixed_hz = LogSmoother::new(f64::from(res.fixed_hz), 20.0);
        self.decay = LogSmoother::new_clamped(
            f64::from(res.decay_ms),
            f64::from(RESONATOR_MIN_DECAY_MS),
            f64::from(RESONATOR_MAX_DECAY_MS),
        );
        self.has_cv = ctx.has_cv;
        self.applied = None;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f32(
            &mut self.current.tune_semitones,
            self.target.tune_semitones,
            s32,
        );
        smooth_step_f32(&mut self.current.fine_cents, self.target.fine_cents, s32);
        self.current.fixed_hz = self.fixed_hz.step(s64) as f32;
        smooth_step_f32(&mut self.current.structure, self.target.structure, s32);
        self.current.decay_ms = self.decay.step(s64) as f32;
        smooth_step_f32(&mut self.current.brightness, self.target.brightness, s32);
        smooth_step_f32(&mut self.current.position, self.target.position, s32);
        smooth_step_f32(&mut self.current.mix, self.target.mix, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let res = self.current;
        if let Some(bank) = ctx.resonator_banks.get_mut(usize::from(self.bank_idx)) {
            if self.applied.is_none() || ctx.control_tick {
                let sr = ctx.sample_rate;
                let max_hz = (sr * NYQUIST_SAFE_RATIO).min(f64::from(RESONATOR_MAX_HZ));
                let base_hz = resolve_tracked_pitch_hz(
                    TrackedPitch {
                        mode: res.pitch_tracking,
                        fixed_hz: self.fixed_hz.current(),
                        note_pitch: ctx.note_pitch,
                        rack_tune: ctx.rack_tune,
                        tune_semitones: res.tune_semitones,
                        fine_cents: res.fine_cents,
                        pitch_cv: inputs.pitch_cv,
                    },
                    f64::from(RESONATOR_MIN_HZ),
                    max_hz,
                    440.0,
                );
                let eff_bright = if self.has_cv {
                    sanitize_clamp_f32(res.brightness + inputs.cv_mono() as f32, 0.0, 1.0, 0.65)
                } else {
                    sanitize_clamp_f32(res.brightness, 0.0, 1.0, 0.65)
                };
                let wanted = Applied {
                    mode: res.mode,
                    f0_hz: base_hz,
                    structure: res.structure,
                    decay_ms: self.decay.current() as f32,
                    brightness: eff_bright,
                    position: res.position,
                };
                if self
                    .applied
                    .is_none_or(|applied| applied.is_stale_for(&wanted))
                {
                    bank.set_parameters(
                        wanted.mode,
                        wanted.f0_hz,
                        wanted.structure,
                        wanted.decay_ms,
                        wanted.brightness,
                        wanted.position,
                    );
                    self.applied = Some(wanted);
                }
            }
            bank.process_stereo(inputs.in_audio, f64::from(res.mix))
        } else {
            inputs.in_audio
        }
    }

    #[inline]
    fn is_tail_quiet(&self, resonator_banks: &[ModalResonator]) -> bool {
        resonator_banks
            .get(usize::from(self.bank_idx))
            .is_none_or(ModalResonator::quiet)
    }
}
