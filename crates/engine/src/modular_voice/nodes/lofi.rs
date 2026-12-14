//! Lo-Fi bit-depth quantizer and sample-rate decimator voice node.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::lofi::{LoFiProcessor, LOFI_MAX_RATE_HZ, LOFI_MIN_RATE_HZ};
use cadence_dsp::math::{smooth_step_f32, LogSmoother};
use cadence_dsp::resonator::ModalResonator;
use cadence_sound::instrument::LoFiModule;

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct LoFiNode {
    current: LoFiModule,
    target: LoFiModule,
    proc: LoFiProcessor,
    rate: LogSmoother,
}

impl LoFiNode {
    #[inline]
    pub(super) fn new(params: LoFiModule, sample_rate: f64) -> Self {
        Self {
            current: params,
            target: params,
            proc: LoFiProcessor::new(sample_rate),
            rate: LogSmoother::new_clamped(
                f64::from(params.rate_hz),
                f64::from(LOFI_MIN_RATE_HZ),
                f64::from(LOFI_MAX_RATE_HZ),
            ),
        }
    }
}

impl VoiceModule for LoFiNode {
    type Settings = LoFiModule;

    #[inline]
    fn target(&mut self) -> &mut LoFiModule {
        &mut self.target
    }

    #[inline]
    fn sync_target_logs(&mut self) {
        self.rate.set_target(f64::from(self.target.rate_hz));
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let lofi = self.target;
        if !ctx.eff_legato {
            self.current = lofi;
        }

        if ctx.eff_retarget {
            self.proc.set_sample_rate(ctx.sample_rate);
            self.rate.set_target(f64::from(lofi.rate_hz));
            if !ctx.eff_legato {
                self.rate.snap_to_target();
            }
            return;
        }

        self.proc = LoFiProcessor::new(ctx.sample_rate);
        self.rate = LogSmoother::new_clamped(
            f64::from(lofi.rate_hz),
            f64::from(LOFI_MIN_RATE_HZ),
            f64::from(LOFI_MAX_RATE_HZ),
        );
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f32(&mut self.current.bits, self.target.bits, s32);
        smooth_step_f32(&mut self.current.mix, self.target.mix, s32);
        self.current.rate_hz = self.rate.step(s64) as f32;
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let lofi = self.current;
        self.proc.process_stereo(
            inputs.in_audio,
            lofi.bits,
            self.rate.current() as f32,
            lofi.mix,
        )
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.proc.quiet()
    }
}
