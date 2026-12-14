//! Voltage-controlled amplifier and 4-quadrant audio-rate ring modulator voice node.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::math::{smooth_step_f32, TAIL_SILENCE_FLOOR_F64};
use cadence_sound::instrument::VcaModule;

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct VcaNode {
    current: VcaModule,
    target: VcaModule,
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
    type Settings = VcaModule;

    #[inline]
    fn target(&mut self) -> &mut VcaModule {
        &mut self.target
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        if !ctx.eff_legato {
            self.current = self.target;
        }
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f32(&mut self.current.gain, self.target.gain, s32);
        smooth_step_f32(&mut self.current.bias, self.target.bias, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let gain = f64::from(self.current.gain);
        if self.has_cv {
            let bias = f64::from(self.current.bias);
            [
                inputs.in_audio[0] * gain * (bias + inputs.cv_stereo[0]),
                inputs.in_audio[1] * gain * (bias + inputs.cv_stereo[1]),
            ]
        } else {
            [inputs.in_audio[0] * gain, inputs.in_audio[1] * gain]
        }
    }
}
