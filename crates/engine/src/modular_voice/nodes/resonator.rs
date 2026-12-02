//! Physical 32-mode modal resonator voice node referencing the voice's heap-hosted bank pool.

use super::{
    resolve_tracked_pitch_hz, smooth_f32_settled, write_copy_module_normalized, BlockInputs,
    BlockProcessCtx, NodeInputs, ProcessCtx, TrackedPitch, TriggerCtx, TriggerState, VoiceLocks,
    VoiceModule,
};
use crate::modular_voice::ModuleParams;
use cadence_core::dsp::{
    decay_coeff_60db_ms, flush_denormal_f64, mix_seed, sanitize_clamp_f32, stereo_mid_f64,
    LogSmoother, ModalResonator, NoiseGen, NYQUIST_SAFE_RATIO, RESONATOR_MAX_DECAY_MS,
    RESONATOR_MAX_HZ, RESONATOR_MIN_DECAY_MS, RESONATOR_MIN_HZ, TAIL_SILENCE_FLOOR_F64,
};
use cadence_core::rack::{
    ModuleKind, ModuleKindTag, ModuleParam, NoiseColor, ResonatorMode, ResonatorModule,
    MAX_RESONATORS_PER_ZONE,
};

const INTERNAL_STRIKE_DECAY_MS: f64 = 12.0;
const INTERNAL_STRIKE_GAIN: f64 = 1.5;
const RES_REL_UPDATE_EPS: f64 = 1e-4;
const RES_HZ_DECAY_UPDATE_FLOOR: f64 = 0.01;
const RES_PARAM_UPDATE_EPS: f32 = 1e-4;

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct ResonatorNode {
    current: ResonatorModule,
    pub target: ResonatorModule,
    bank_idx: u8,
    fixed_hz: LogSmoother,
    decay: LogSmoother,
    has_in: bool,
    has_cv: bool,
    exciter_amp: f64,
    exciter_decay: f64,
    noise: NoiseGen,
    applied_mode: ResonatorMode,
    applied_f0_hz: f64,
    applied_structure: f32,
    applied_decay_ms: f32,
    applied_brightness: f32,
    applied_position: f32,
    initialized: bool,
    #[cfg(test)]
    param_update_count: u32,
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
            has_in: true,
            has_cv: false,
            exciter_amp: 0.0,
            exciter_decay: 0.0,
            noise: NoiseGen::new(1, 48_000.0),
            applied_mode: params.mode,
            applied_f0_hz: 0.0,
            applied_structure: -1.0,
            applied_decay_ms: -1.0,
            applied_brightness: -1.0,
            applied_position: -1.0,
            initialized: false,
            #[cfg(test)]
            param_update_count: 0,
        }
    }

    /// Maximum of the current smoothed decay and sanitized target decay in milliseconds
    /// for post-gate resonator tail sizing (handles legato and continuous decay changes).
    #[inline]
    pub(in crate::modular_voice) fn max_tail_decay_ms(&self) -> f64 {
        self.decay.current().max(self.decay.target())
    }

    #[cfg(test)]
    pub(in crate::modular_voice) fn applied_f0_hz(&self) -> f64 {
        self.applied_f0_hz
    }

    #[cfg(test)]
    pub(in crate::modular_voice) fn param_update_count(&self) -> u32 {
        self.param_update_count
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn sync_bank_params(
        &mut self,
        bank: &mut ModalResonator,
        res: ResonatorModule,
        sr: f64,
        note_pitch: f64,
        rack_tune: f64,
        pitch_cv: f64,
        cv_mono: f64,
    ) {
        let max_hz = (sr * NYQUIST_SAFE_RATIO).min(f64::from(RESONATOR_MAX_HZ));
        let base_hz = resolve_tracked_pitch_hz(
            TrackedPitch {
                mode: res.pitch_tracking,
                fixed_hz: self.fixed_hz.current(),
                note_pitch,
                rack_tune,
                tune_semitones: res.tune_semitones,
                fine_cents: res.fine_cents,
                pitch_cv,
            },
            f64::from(RESONATOR_MIN_HZ),
            max_hz,
            440.0,
        );
        let eff_bright = if self.has_cv {
            sanitize_clamp_f32(res.brightness + cv_mono as f32, 0.0, 1.0, 0.65)
        } else {
            sanitize_clamp_f32(res.brightness, 0.0, 1.0, 0.65)
        };
        let decay_ms = self.decay.current() as f32;
        let needs_update = !self.initialized
            || self.applied_mode != res.mode
            || (base_hz - self.applied_f0_hz).abs()
                > (self.applied_f0_hz * RES_REL_UPDATE_EPS).max(RES_HZ_DECAY_UPDATE_FLOOR)
            || (res.structure - self.applied_structure).abs() > RES_PARAM_UPDATE_EPS
            || f64::from((decay_ms - self.applied_decay_ms).abs())
                > (f64::from(self.applied_decay_ms) * RES_REL_UPDATE_EPS)
                    .max(RES_HZ_DECAY_UPDATE_FLOOR)
            || (eff_bright - self.applied_brightness).abs() > RES_PARAM_UPDATE_EPS
            || (res.position - self.applied_position).abs() > RES_PARAM_UPDATE_EPS;
        if needs_update {
            bank.set_parameters(
                res.mode,
                base_hz,
                res.structure,
                decay_ms,
                eff_bright,
                res.position,
            );
            self.applied_mode = res.mode;
            self.applied_f0_hz = base_hz;
            self.applied_structure = res.structure;
            self.applied_decay_ms = decay_ms;
            self.applied_brightness = eff_bright;
            self.applied_position = res.position;
            self.initialized = true;
            #[cfg(test)]
            {
                self.param_update_count = self.param_update_count.saturating_add(1);
            }
        }
    }
}

impl VoiceModule for ResonatorNode {
    #[inline]
    fn tag(&self) -> ModuleKindTag {
        ModuleKindTag::Resonator
    }

    #[inline]
    fn target_params(&self) -> ModuleParams {
        ModuleParams::Resonator(self.target)
    }

    #[inline]
    fn write_target_normalized(
        &mut self,
        param: ModuleParam,
        norm: f32,
        total_frames: usize,
    ) -> bool {
        write_copy_module_normalized(
            &mut self.target,
            ModuleKind::Resonator,
            |k| match k {
                ModuleKind::Resonator(m) => Some(m),
                _ => None,
            },
            param,
            norm,
            total_frames,
        )
    }

    #[inline]
    fn sync_target_logs(&mut self) {
        self.fixed_hz.set_target(f64::from(self.target.fixed_hz));
        self.decay.set_target(f64::from(self.target.decay_ms));
    }

    #[inline]
    fn update_continuous(&mut self, src: &ModuleKind, module_id: u16, locks: VoiceLocks<'_>) {
        let ModuleKind::Resonator(s) = src else {
            return;
        };
        if !locks.is_module_locked(module_id, ModuleParam::Tune) {
            self.target.tune_semitones = s.tune_semitones;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Fine) {
            self.target.fine_cents = s.fine_cents;
        }
        if !locks.is_module_locked(module_id, ModuleParam::FixedHz) {
            self.target.fixed_hz = s.fixed_hz;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Structure) {
            self.target.structure = s.structure;
        }
        if !locks.is_module_locked(module_id, ModuleParam::ResonatorDecay) {
            self.target.decay_ms = s.decay_ms;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Brightness) {
            self.target.brightness = s.brightness;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Position) {
            self.target.position = s.position;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Mix) {
            self.target.mix = s.mix;
        }
        self.sync_target_logs();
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
                    self.initialized = false;
                }
            }
            self.has_in = ctx.has_in;
            self.has_cv = ctx.has_cv;
            self.exciter_decay = decay_coeff_60db_ms(INTERNAL_STRIKE_DECAY_MS, ctx.sample_rate);
            self.fixed_hz.set_target(f64::from(res.fixed_hz));
            self.decay.set_target(f64::from(res.decay_ms));
            if !ctx.eff_legato {
                self.fixed_hz.snap_to_target();
                self.decay.snap_to_target();
                self.initialized = false;
                if !ctx.has_in {
                    self.noise = NoiseGen::new(
                        mix_seed(ctx.base_seed, u32::from(ctx.mod_id)),
                        ctx.sample_rate,
                    );
                    self.exciter_amp = f64::from(ctx.vel).clamp(0.0, 1.0) * INTERNAL_STRIKE_GAIN;
                }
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
        self.has_in = ctx.has_in;
        self.has_cv = ctx.has_cv;
        self.exciter_decay = decay_coeff_60db_ms(INTERNAL_STRIKE_DECAY_MS, ctx.sample_rate);
        if ctx.has_in {
            self.exciter_amp = 0.0;
        } else {
            self.noise = NoiseGen::new(
                mix_seed(ctx.base_seed, u32::from(ctx.mod_id)),
                ctx.sample_rate,
            );
            self.exciter_amp = f64::from(ctx.vel).clamp(0.0, 1.0) * INTERNAL_STRIKE_GAIN;
        }
        self.applied_mode = res.mode;
        self.applied_f0_hz = 0.0;
        self.applied_structure = -1.0;
        self.applied_decay_ms = -1.0;
        self.applied_brightness = -1.0;
        self.applied_position = -1.0;
        self.initialized = false;
        #[cfg(test)]
        {
            self.param_update_count = 0;
        }
    }

    #[inline]
    fn on_gate_retrig(&mut self, sample_rate: f64, vel: f32, seed: u32) {
        self.current.mode = self.target.mode;
        self.current.pitch_tracking = self.target.pitch_tracking;
        self.sync_target_logs();
        if !self.has_in {
            self.exciter_decay = decay_coeff_60db_ms(INTERNAL_STRIKE_DECAY_MS, sample_rate);
            self.noise = NoiseGen::new(seed, sample_rate);
            self.exciter_amp = f64::from(vel).clamp(0.0, 1.0) * INTERNAL_STRIKE_GAIN;
        }
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) -> bool {
        let s32 = s64 as f32;
        let mut settled = smooth_f32_settled(
            &mut self.current.tune_semitones,
            self.target.tune_semitones,
            s32,
        );
        settled &= smooth_f32_settled(&mut self.current.fine_cents, self.target.fine_cents, s32);
        self.current.fixed_hz = self.fixed_hz.step(s64) as f32;
        settled &= self.fixed_hz.is_settled();
        settled &= smooth_f32_settled(&mut self.current.structure, self.target.structure, s32);
        self.current.decay_ms = self.decay.step(s64) as f32;
        settled &= self.decay.is_settled();
        settled &= smooth_f32_settled(&mut self.current.brightness, self.target.brightness, s32);
        settled &= smooth_f32_settled(&mut self.current.position, self.target.position, s32);
        settled &= smooth_f32_settled(&mut self.current.mix, self.target.mix, s32);
        settled
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let res = self.current;
        if let Some(bank) = ctx.resonator_banks.get_mut(usize::from(self.bank_idx)) {
            if !self.initialized || ctx.control_tick {
                self.sync_bank_params(
                    bank,
                    res,
                    ctx.sample_rate,
                    ctx.note_pitch,
                    ctx.rack_tune,
                    inputs.pitch_cv,
                    inputs.cv_mono(),
                );
            }
            let in_audio = if self.exciter_amp > TAIL_SILENCE_FLOOR_F64 {
                let exc = self.noise.next_sample(NoiseColor::White) * self.exciter_amp;
                self.exciter_amp *= self.exciter_decay;
                if self.exciter_amp <= TAIL_SILENCE_FLOOR_F64 {
                    self.exciter_amp = 0.0;
                }
                [inputs.in_audio[0] + exc, inputs.in_audio[1] + exc]
            } else {
                inputs.in_audio
            };
            bank.process_stereo(in_audio, f64::from(res.mix))
        } else {
            inputs.in_audio
        }
    }

    #[inline]
    fn process_block(
        &mut self,
        inputs: &BlockInputs<'_>,
        ctx: &mut BlockProcessCtx<'_>,
        out: &mut [[f64; 2]],
    ) {
        let res = self.current;
        let sr = ctx.sample_rate;
        let note_pitch = ctx.note_pitch;
        let rack_tune = ctx.rack_tune;
        let start_ctrl = ctx.start_ctrl;
        let ctrl_mask = ctx.ctrl_mask;
        let Some(bank) = ctx.resonator_banks.get_mut(usize::from(self.bank_idx)) else {
            for (x, dst) in inputs.in_audio.iter().zip(out.iter_mut()) {
                *dst = [flush_denormal_f64(x[0]), flush_denormal_f64(x[1])];
            }
            return;
        };
        let mix = f64::from(res.mix);

        for (i, dst) in out.iter_mut().enumerate() {
            let control_tick = (start_ctrl.wrapping_add(i as u32) & ctrl_mask) == 0;
            if !self.initialized || control_tick {
                self.sync_bank_params(
                    bank,
                    res,
                    sr,
                    note_pitch,
                    rack_tune,
                    inputs.pitch_cv[i],
                    stereo_mid_f64(inputs.cv_stereo[i]),
                );
            }
            let x = inputs.in_audio[i];
            let in_audio = if self.exciter_amp > TAIL_SILENCE_FLOOR_F64 {
                let exc = self.noise.next_sample(NoiseColor::White) * self.exciter_amp;
                self.exciter_amp *= self.exciter_decay;
                if self.exciter_amp <= TAIL_SILENCE_FLOOR_F64 {
                    self.exciter_amp = 0.0;
                }
                [x[0] + exc, x[1] + exc]
            } else {
                x
            };
            let y = bank.process_stereo(in_audio, mix);
            *dst = [flush_denormal_f64(y[0]), flush_denormal_f64(y[1])];
        }
    }

    #[inline]
    fn is_tail_quiet(&self, resonator_banks: &[ModalResonator]) -> bool {
        self.exciter_amp <= TAIL_SILENCE_FLOOR_F64
            && resonator_banks
                .get(usize::from(self.bank_idx))
                .is_none_or(ModalResonator::quiet)
    }
}
