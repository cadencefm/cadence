//! Drive module controls, locks and voltage input.

use super::{
    write_copy_module_normalized, NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceLocks,
    VoiceModule,
};
use crate::modular_voice::ModuleParams;
use cadence_core::dsp::{ModalResonator, VoiceDrive};
use cadence_core::rack::{ModuleKind, ModuleKindTag, ModuleParam};

impl VoiceModule for VoiceDrive {
    #[inline]
    fn tag(&self) -> ModuleKindTag {
        ModuleKindTag::Drive
    }

    #[inline]
    fn target_params(&self) -> ModuleParams {
        ModuleParams::Drive(self.target())
    }

    #[inline]
    fn write_target_normalized(
        &mut self,
        param: ModuleParam,
        norm: f32,
        total_frames: usize,
    ) -> bool {
        let mut target = self.target();
        let written = write_copy_module_normalized(
            &mut target,
            ModuleKind::Drive,
            |k| match k {
                ModuleKind::Drive(m) => Some(m),
                _ => None,
            },
            param,
            norm,
            total_frames,
        );
        if written {
            self.set_target(target);
        }
        written
    }

    #[inline]
    fn update_continuous(&mut self, src: &ModuleKind, module_id: u16, locks: VoiceLocks<'_>) {
        let ModuleKind::Drive(s) = src else {
            return;
        };
        let mut target = self.target();
        if !locks.is_module_locked(module_id, ModuleParam::Drive) {
            target.drive = s.drive;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Asymmetry) {
            target.asymmetry = s.asymmetry;
        }
        if !locks.is_module_locked(module_id, ModuleParam::ToneHz) {
            target.tone_hz = s.tone_hz;
        }
        if !locks.is_module_locked(module_id, ModuleParam::OutputDb) {
            target.output_db = s.output_db;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Mix) {
            target.mix = s.mix;
        }
        if !locks.is_module_locked(module_id, ModuleParam::DcBlock) {
            target.dc_block = s.dc_block;
        }
        self.set_target(target);
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        if ctx.eff_retarget {
            self.retarget(ctx.sample_rate, ctx.eff_legato);
        } else {
            *self = Self::new(self.target(), ctx.sample_rate);
        }
    }

    #[inline]
    fn smooth_step(&mut self, coeff: f64) {
        self.advance_controls(coeff);
    }

    #[inline]
    fn control_tick(&mut self, sample_rate: f64) {
        self.update_tone(sample_rate);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        self.process_stereo(inputs.in_audio, inputs.cv_mono())
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.quiet()
    }
}
