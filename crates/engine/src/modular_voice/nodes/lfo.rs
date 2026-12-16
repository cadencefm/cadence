//! Tempo-syncable multi-shape LFO voice node with Sample/Hold PRNG.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::noise::XorShift32;
use cadence_dsp::osc::phase_wrap;
use cadence_dsp::smooth::{LogSmoother, Pace};
use cadence_sound::instrument::{LfoModule, ModuleParam};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct LfoNode {
    current: LfoModule,
    target: LfoModule,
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
            rate: LogSmoother::new(f64::from(params.rate_hz), 0.01),
        }
    }
}

impl VoiceModule for LfoNode {
    type Settings = LfoModule;

    #[inline]
    fn target(&mut self) -> &mut LfoModule {
        &mut self.target
    }

    #[inline]
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        if param == ModuleParam::LfoRate {
            self.rate.aim(f64::from(self.target.rate_hz), pace);
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let lfo = self.target;
        // Its rate is where its smoother has it on every frame, so only the rate glides.
        self.current = lfo;
        if ctx.taking_over {
            self.sync_targets(Pace::Glide);
            if !ctx.carrying_on && lfo.retrigger {
                self.phase = 0.0;
            }
            return;
        }

        let mut rng = XorShift32::new(ctx.base_seed.wrapping_add(0xa511_e9b3).wrapping_add(
            u32::from(ctx.module.get()).wrapping_mul(cadence_dsp::noise::SECONDARY_WEYL_SALT_32),
        ));
        self.hold = rng.next_bipolar_f64();
        self.rng = rng;
        self.phase = if lfo.retrigger {
            0.0
        } else {
            phase_wrap(ctx.clock * lfo.effective_hz(ctx.bpm))
        };
        self.rate = LogSmoother::new(f64::from(lfo.rate_hz), 0.01);
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        self.current.rate_hz = self.rate.step(s64) as f32;
    }

    #[inline]
    fn process(&mut self, _inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let lfo = self.current;
        let val = lfo.eval_sample(self.phase, self.hold);
        let old_phase = self.phase;
        self.phase = phase_wrap(self.phase + lfo.effective_hz(ctx.bpm) / ctx.sample_rate);
        if self.phase < old_phase {
            self.hold = self.rng.next_bipolar_f64();
        }
        [val, val]
    }
}
