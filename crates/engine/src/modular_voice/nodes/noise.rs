//! White/Pink noise generator voice node with independent TPT 1-pole HPF and LPF band shaping.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::{TptOnePoleHpf, TptOnePoleLpf};
use cadence_dsp::math::{smooth_step_f32, LogSmoother};
use cadence_dsp::noise::{mix_seed, NoiseGen, NOISE_HPF_BYPASS_HZ, NOISE_LPF_BYPASS_HZ};
use cadence_sound::instrument::NoiseModule;

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct NoiseNode {
    current: NoiseModule,
    target: NoiseModule,
    gen: NoiseGen,
    hpf: TptOnePoleHpf,
    lpf: TptOnePoleLpf,
    hp: LogSmoother,
    lp: LogSmoother,
    cached_hp_key: (u64, u64),
    cached_lp_key: (u64, u64),
}

impl NoiseNode {
    #[inline]
    pub(super) fn new(params: NoiseModule, sample_rate: f64) -> Self {
        let hp = LogSmoother::new(f64::from(params.highpass_hz), 20.0);
        let lp = LogSmoother::new(f64::from(params.lowpass_hz), 20.0);
        let sr_bits = sample_rate.to_bits();
        Self {
            current: params,
            target: params,
            gen: NoiseGen::new(1, sample_rate),
            hpf: TptOnePoleHpf::new(sample_rate, hp.current()),
            lpf: TptOnePoleLpf::new(sample_rate, lp.current()),
            cached_hp_key: (hp.current().to_bits(), sr_bits),
            cached_lp_key: (lp.current().to_bits(), sr_bits),
            hp,
            lp,
        }
    }
}

impl VoiceModule for NoiseNode {
    type Settings = NoiseModule;

    #[inline]
    fn target(&mut self) -> &mut NoiseModule {
        &mut self.target
    }

    #[inline]
    fn sync_target_logs(&mut self) {
        self.hp.set_target(f64::from(self.target.highpass_hz));
        self.lp.set_target(f64::from(self.target.lowpass_hz));
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let noise = self.target;
        if ctx.eff_legato {
            self.current.color = noise.color;
        } else {
            self.current = noise;
        }

        if ctx.eff_retarget {
            self.gen.set_sample_rate(ctx.sample_rate);
            self.hp.set_target(f64::from(noise.highpass_hz));
            self.lp.set_target(f64::from(noise.lowpass_hz));
            if !ctx.eff_legato {
                self.hp.snap_to_target();
                self.lp.snap_to_target();
                let hp_hz = self.hp.current();
                let lp_hz = self.lp.current();
                let sr_bits = ctx.sample_rate.to_bits();
                self.hpf.set_cutoff(ctx.sample_rate, hp_hz);
                self.lpf.set_cutoff(ctx.sample_rate, lp_hz);
                self.cached_hp_key = (hp_hz.to_bits(), sr_bits);
                self.cached_lp_key = (lp_hz.to_bits(), sr_bits);
            }
            return;
        }

        let seed = mix_seed(ctx.base_seed, u32::from(ctx.module.get()));
        self.gen = NoiseGen::new(seed, ctx.sample_rate);
        self.hp = LogSmoother::new(f64::from(noise.highpass_hz), 20.0);
        self.lp = LogSmoother::new(f64::from(noise.lowpass_hz), 20.0);
        let hp_hz = self.hp.current();
        let lp_hz = self.lp.current();
        let sr_bits = ctx.sample_rate.to_bits();
        self.hpf = TptOnePoleHpf::new(ctx.sample_rate, hp_hz);
        self.lpf = TptOnePoleLpf::new(ctx.sample_rate, lp_hz);
        self.cached_hp_key = (hp_hz.to_bits(), sr_bits);
        self.cached_lp_key = (lp_hz.to_bits(), sr_bits);
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f32(&mut self.current.level, self.target.level, s32);
        self.current.highpass_hz = self.hp.step(s64) as f32;
        self.current.lowpass_hz = self.lp.step(s64) as f32;
    }

    #[inline]
    fn control_tick(&mut self, sample_rate: f64) {
        let sr_bits = sample_rate.to_bits();
        let hp_hz = self.hp.current();
        let hp_key = (hp_hz.to_bits(), sr_bits);
        if hp_key != self.cached_hp_key {
            self.cached_hp_key = hp_key;
            self.hpf.set_cutoff(sample_rate, hp_hz);
        }
        let lp_hz = self.lp.current();
        let lp_key = (lp_hz.to_bits(), sr_bits);
        if lp_key != self.cached_lp_key {
            self.cached_lp_key = lp_key;
            self.lpf.set_cutoff(sample_rate, lp_hz);
        }
    }

    #[inline]
    fn process(&mut self, _inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let noise = self.current;
        let colored = self.gen.next_sample(noise.color);
        let hp = if f64::from(noise.highpass_hz) > NOISE_HPF_BYPASS_HZ {
            self.hpf.process_mono(colored)
        } else {
            colored
        };
        let lp = if f64::from(noise.lowpass_hz) < NOISE_LPF_BYPASS_HZ {
            self.lpf.process_mono(hp)
        } else {
            hp
        };
        let v = lp * f64::from(noise.level);
        [v, v]
    }
}
