//! White/Pink noise generator voice node with independent TPT 1-pole HPF and LPF band shaping.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::{TptOnePoleHpf, TptOnePoleLpf, HIGH_PASS_OFF_HZ};
use cadence_dsp::noise::{mix_seed, NoiseGen, NOISE_LPF_BYPASS_HZ};
use cadence_dsp::smooth::{smooth_step, LogSmoother};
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
    /// The cutoffs, as bits, the high-pass and the low-pass are tuned to.
    hp_tuned: u64,
    lp_tuned: u64,
}

impl NoiseNode {
    #[inline]
    pub(super) fn new(params: NoiseModule, sample_rate: f64) -> Self {
        let hp = LogSmoother::new(f64::from(params.highpass_hz), 20.0);
        let lp = LogSmoother::new(f64::from(params.lowpass_hz), 20.0);
        Self {
            current: params,
            target: params,
            gen: NoiseGen::new(1, sample_rate),
            hpf: TptOnePoleHpf::new(sample_rate, hp.current()),
            lpf: TptOnePoleLpf::new(sample_rate, lp.current()),
            hp_tuned: hp.current().to_bits(),
            lp_tuned: lp.current().to_bits(),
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
        if ctx.carrying_on {
            self.current.color = noise.color;
        } else {
            self.current = noise;
        }

        if ctx.taking_over {
            self.hp.set_target(f64::from(noise.highpass_hz));
            self.lp.set_target(f64::from(noise.lowpass_hz));
            if !ctx.carrying_on {
                self.hp.snap_to_target();
                self.lp.snap_to_target();
                let hp_hz = self.hp.current();
                let lp_hz = self.lp.current();
                self.hpf.set_cutoff(ctx.sample_rate, hp_hz);
                self.lpf.set_cutoff(ctx.sample_rate, lp_hz);
                self.hp_tuned = hp_hz.to_bits();
                self.lp_tuned = lp_hz.to_bits();
            }
            return;
        }

        let seed = mix_seed(ctx.base_seed, u32::from(ctx.module.get()));
        self.gen = NoiseGen::new(seed, ctx.sample_rate);
        self.hp = LogSmoother::new(f64::from(noise.highpass_hz), 20.0);
        self.lp = LogSmoother::new(f64::from(noise.lowpass_hz), 20.0);
        let hp_hz = self.hp.current();
        let lp_hz = self.lp.current();
        self.hpf = TptOnePoleHpf::new(ctx.sample_rate, hp_hz);
        self.lpf = TptOnePoleLpf::new(ctx.sample_rate, lp_hz);
        self.hp_tuned = hp_hz.to_bits();
        self.lp_tuned = lp_hz.to_bits();
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step(&mut self.current.level, self.target.level, s32);
        self.current.highpass_hz = self.hp.step(s64) as f32;
        self.current.lowpass_hz = self.lp.step(s64) as f32;
    }

    #[inline]
    fn control_tick(&mut self, sample_rate: f64) {
        let hp_hz = self.hp.current();
        if hp_hz.to_bits() != self.hp_tuned {
            self.hp_tuned = hp_hz.to_bits();
            self.hpf.set_cutoff(sample_rate, hp_hz);
        }
        let lp_hz = self.lp.current();
        if lp_hz.to_bits() != self.lp_tuned {
            self.lp_tuned = lp_hz.to_bits();
            self.lpf.set_cutoff(sample_rate, lp_hz);
        }
    }

    #[inline]
    fn process(&mut self, _inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let noise = self.current;
        let colored = self.gen.next_sample(noise.color);
        let hp = if f64::from(noise.highpass_hz) > HIGH_PASS_OFF_HZ {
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

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        body_and_noise_zone, build_zone, cable, module, of, sounding, spec, start,
    };
    use cadence_dsp::noise::NoiseColor;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{InPort, ModuleKind, NoiseModule, OutModule};

    #[test]
    fn noise_patched_past_a_lowpass_keeps_its_highs() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let zone = body_and_noise_zone();
        let mut voice = sounding(sr, &spec(&zone, 120.0), start(48, Some(100)));
        // Advance 50 ms (2400 frames): BodyEnv (5 ms) is done, NoiseEnv (300 ms) is still active!
        let mut late_energy = 0.0;
        let mut hf_diff = 0.0;
        let mut prev = 0.0;
        for i in 0..4800 {
            let f = voice.next_frame(of(&bank));
            if i >= 2400 {
                let s = f64::from(f[0]);
                late_energy += s * s;
                hf_diff += (s - prev).powi(2);
                prev = s;
            }
        }
        assert!(
            late_energy > 1.0,
            "post-filter noise must remain audible: {late_energy}"
        );
        assert!(
            hf_diff > late_energy * 0.8,
            "4 kHz HPF post-filter noise must preserve HF crispness: hf_diff={hf_diff}, energy={late_energy}"
        );
    }

    #[test]
    fn pink_noise_tilts_lower_than_white() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // Pink vs White noise spectral tilt check (mean squared sample delta / energy).
        let measure_hf_ratio = |color: NoiseColor| -> f64 {
            let nz = build_zone(
                vec![
                    module(
                        1,
                        "N",
                        ModuleKind::Noise(NoiseModule {
                            color,
                            highpass_hz: 20.0,
                            lowpass_hz: 20_000.0,
                            level: 0.8,
                        }),
                    ),
                    module(2, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![cable(1, 1, 2, InPort::In, 1.0)],
            );
            let mut vn = sounding(sr, &spec(&nz, 120.0), start(60, None));
            let (mut e, mut d, mut last) = (0.0, 0.0, 0.0);
            for _ in 0..16_000 {
                let s = f64::from(vn.next_frame(of(&bank))[0]);
                e += s * s;
                d += (s - last).powi(2);
                last = s;
            }
            d / e.max(1e-12)
        };
        let white_tilt = measure_hf_ratio(NoiseColor::White);
        let pink_tilt = measure_hf_ratio(NoiseColor::Pink);
        assert!(
            pink_tilt < white_tilt * 0.45,
            "Pink noise must have much warmer HF/LF ratio than White: pink={pink_tilt:.3} vs white={white_tilt:.3}"
        );
    }
}
