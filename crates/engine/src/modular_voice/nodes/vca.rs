//! Voltage-controlled amplifier and 4-quadrant audio-rate ring modulator voice node.

use super::{
    process_single_frame_via_block, smooth_f32_settled, BlockInputs, BlockProcessCtx, NodeInputs,
    ProcessCtx, TriggerCtx, TriggerState, VoiceLocks, VoiceModule,
};
use cadence_core::dsp::{flush_denormal_f64, TAIL_SILENCE_FLOOR_F64};
use cadence_core::rack::{ModuleKind, ModuleParam, VcaModule};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct VcaNode {
    current: VcaModule,
    pub target: VcaModule,
    has_cv: bool,
}

impl VcaNode {
    #[inline]
    pub(super) fn new(params: VcaModule) -> Self {
        Self {
            current: params,
            target: params,
            has_cv: false,
        }
    }

    /// True when both the smoothed and target DC bias sit within [`TAIL_SILENCE_FLOOR_F64`],
    /// guaranteeing an envelope-gated VCA passes exact silence once its CV reaches zero.
    #[inline]
    pub(in crate::modular_voice) fn is_bias_closed(&self) -> bool {
        f64::from(self.current.bias).abs() <= TAIL_SILENCE_FLOOR_F64
            && f64::from(self.target.bias).abs() <= TAIL_SILENCE_FLOOR_F64
    }
}

impl VoiceModule for VcaNode {
    impl_voice_module_targets!(Vca);

    #[inline]
    fn update_continuous(&mut self, src: &ModuleKind, module_id: u16, locks: VoiceLocks<'_>) {
        let ModuleKind::Vca(s) = src else {
            return;
        };
        if !locks.is_module_locked(module_id, ModuleParam::VcaGain) {
            self.target.gain = s.gain;
        }
        if !locks.is_module_locked(module_id, ModuleParam::VcaBias) {
            self.target.bias = s.bias;
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        if !ctx.eff_legato {
            self.current = self.target;
        }
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) -> bool {
        let s32 = s64 as f32;
        let mut settled = smooth_f32_settled(&mut self.current.gain, self.target.gain, s32);
        settled &= smooth_f32_settled(&mut self.current.bias, self.target.bias, s32);
        settled
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        process_single_frame_via_block(self, inputs, ctx)
    }

    #[inline]
    fn process_block(
        &mut self,
        inputs: &BlockInputs<'_>,
        _ctx: &mut BlockProcessCtx<'_>,
        out: &mut [[f64; 2]],
    ) {
        let gain = f64::from(self.current.gain);
        if self.has_cv {
            let bias = f64::from(self.current.bias);
            for ((x, cv), dst) in inputs
                .in_audio
                .iter()
                .zip(inputs.cv_stereo.iter())
                .zip(out.iter_mut())
            {
                *dst = [
                    flush_denormal_f64(x[0] * gain * (bias + cv[0])),
                    flush_denormal_f64(x[1] * gain * (bias + cv[1])),
                ];
            }
        } else {
            for (x, dst) in inputs.in_audio.iter().zip(out.iter_mut()) {
                *dst = [
                    flush_denormal_f64(x[0] * gain),
                    flush_denormal_f64(x[1] * gain),
                ];
            }
        }
    }
}
