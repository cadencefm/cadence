//! Tempo-syncable multi-shape LFO voice node with Sample/Hold PRNG.

use super::{
    process_single_frame_via_block, BlockInputs, BlockProcessCtx, NodeInputs, ProcessCtx,
    TriggerCtx, TriggerState, VoiceLocks, VoiceModule,
};
use cadence_core::dsp::{
    eval_lfo_shape_f64, flush_denormal_f64, phase_wrap, LogSmoother, XorShift32,
};
use cadence_core::rack::{LfoModule, ModuleKind, ModuleParam};

const LFO_MIN_RATE_HZ: f64 = 0.01;
const LFO_SEED_SALT: u32 = 0xa511_e9b3;

#[inline]
fn apply_lfo_polarity(bipolar_sample: f64, is_bipolar: bool) -> f64 {
    if is_bipolar {
        bipolar_sample
    } else {
        0.5 * (bipolar_sample + 1.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct LfoNode {
    current: LfoModule,
    pub target: LfoModule,
    phase: f64,
    rng: XorShift32,
    hold: f64,
    rate: LogSmoother,
}

impl LfoNode {
    #[inline]
    pub(super) fn new(params: LfoModule) -> Self {
        Self {
            current: params,
            target: params,
            phase: 0.0,
            rng: XorShift32::new(1),
            hold: 0.0,
            rate: LogSmoother::new(f64::from(params.rate_hz), LFO_MIN_RATE_HZ),
        }
    }
}

impl VoiceModule for LfoNode {
    impl_voice_module_targets!(Lfo);

    #[inline]
    fn sync_target_logs(&mut self) {
        self.rate.set_target(f64::from(self.target.rate_hz));
    }

    #[inline]
    fn update_continuous(&mut self, src: &ModuleKind, module_id: u16, locks: VoiceLocks<'_>) {
        let ModuleKind::Lfo(s) = src else {
            return;
        };
        if !locks.is_module_locked(module_id, ModuleParam::LfoRate) {
            self.target.rate_hz = s.rate_hz;
        }
        self.sync_target_logs();
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let lfo = self.target;
        if ctx.eff_legato {
            self.current.shape = lfo.shape;
            self.current.sync = lfo.sync;
            self.current.division_steps = lfo.division_steps;
            self.current.retrigger = lfo.retrigger;
            self.current.bipolar = lfo.bipolar;
        } else {
            self.current = lfo;
        }

        if ctx.eff_retarget {
            self.rate.set_target(f64::from(lfo.rate_hz));
            if !ctx.eff_legato {
                self.rate.snap_to_target();
                if lfo.retrigger {
                    self.phase = 0.0;
                }
            }
            return;
        }

        let mut rng = XorShift32::new(ctx.base_seed.wrapping_add(LFO_SEED_SALT).wrapping_add(
            u32::from(ctx.mod_id).wrapping_mul(cadence_core::dsp::SECONDARY_WEYL_SALT_32),
        ));
        self.hold = rng.next_bipolar_f64();
        self.rng = rng;
        self.phase = if lfo.retrigger {
            0.0
        } else {
            phase_wrap(ctx.clock * lfo.effective_hz(ctx.bpm))
        };
        self.rate = LogSmoother::new(f64::from(lfo.rate_hz), LFO_MIN_RATE_HZ);
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) -> bool {
        self.current.rate_hz = self.rate.step(s64) as f32;
        self.rate.is_settled()
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        process_single_frame_via_block(self, inputs, ctx)
    }

    #[inline]
    fn process_block(
        &mut self,
        _inputs: &BlockInputs<'_>,
        ctx: &mut BlockProcessCtx<'_>,
        out: &mut [[f64; 2]],
    ) {
        let lfo = self.current;
        let inc = lfo.effective_hz(ctx.bpm) / ctx.sample_rate;
        let shape = lfo.shape;
        let is_bipolar = lfo.bipolar;
        for dst in out.iter_mut() {
            let bipolar = eval_lfo_shape_f64(shape, self.phase, self.hold);
            let val = flush_denormal_f64(apply_lfo_polarity(bipolar, is_bipolar));
            let old_phase = self.phase;
            self.phase = phase_wrap(self.phase + inc);
            if self.phase < old_phase {
                self.hold = self.rng.next_bipolar_f64();
            }
            *dst = [val, val];
        }
    }
}
