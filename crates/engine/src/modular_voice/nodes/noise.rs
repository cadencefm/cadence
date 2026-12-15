//! White/Pink noise generator voice node with independent TPT 1-pole HPF and LPF band shaping.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::{TptOnePoleHpf, TptOnePoleLpf};
use cadence_dsp::bounds::{at_end_stop, End, NOISE_HIGHPASS_HZ};
use cadence_dsp::noise::{mix_seed, NoiseGen};
use cadence_dsp::smooth::{smooth_step, LogSmoother};
use cadence_sound::instrument::{ModuleParam, NoiseModule};
use std::ops::RangeInclusive;

/// The range the low-pass's setting is asked for within, as the module's table gives it.
fn lowpass_range() -> RangeInclusive<f32> {
    let span = ModuleParam::LowpassHz.spec().span();
    span.low..=span.high
}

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
        if !ctx.carrying_on {
            // A note struck plays the noise its seed gives, from the start.
            let seed = mix_seed(ctx.base_seed, u32::from(ctx.module.get()));
            self.gen = NoiseGen::new(seed, ctx.sample_rate);
        }
        if ctx.taking_over {
            // Its level and its filters glide, and the filters keep what they hold.
            self.current.color = noise.color;
            self.hp.set_target(f64::from(noise.highpass_hz));
            self.lp.set_target(f64::from(noise.lowpass_hz));
            return;
        }
        self.current = noise;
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

    /// Each filter goes on hearing the noise while its setting stands at the end of its
    /// range that takes it out of the path, so it comes back in as though it had never
    /// left.
    #[inline]
    fn process(&mut self, _inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let noise = self.current;
        let colored = self.gen.next_sample(noise.color);
        let high_passed = self.hpf.process_mono(colored);
        let hp_out = at_end_stop(
            &NOISE_HIGHPASS_HZ,
            End::Bottom,
            f64::from(noise.highpass_hz),
        );
        let hp = if hp_out { colored } else { high_passed };
        let low_passed = self.lpf.process_mono(hp);
        let lp_out = at_end_stop(&lowpass_range(), End::Top, f64::from(noise.lowpass_hz));
        let lp = if lp_out { hp } else { low_passed };
        let v = lp * f64::from(noise.level);
        [v, v]
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
    use super::NoiseNode;
    use crate::modular_voice::fixture::{
        body_and_noise_zone, build_zone, cable, m, module, of, sounding, spec, start,
    };
    use cadence_dsp::noise::{mix_seed, NoiseColor, NoiseGen};
    use cadence_dsp::smooth::one_pole_coeff_ms;
    use cadence_dsp::tempo::Bpm;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{InPort, ModuleKind, NoiseModule, OutModule};

    const SR: f64 = 48_000.0;

    /// A note on module 1 with `seed`, struck from rest or taking over a sounding voice,
    /// carried on or not.
    fn note(seed: u32, taking_over: bool, carrying_on: bool) -> TriggerCtx {
        TriggerCtx {
            sample_rate: SR,
            bpm: Bpm::DEFAULT,
            module: m(1),
            base_seed: seed,
            clock: 0.0,
            vel: 1.0,
            target_note_pitch: 60.0,
            target_rack_tune: 0.0,
            phase_reset: true,
            taking_over,
            carrying_on,
            has_fm_in: false,
            has_trig_in: false,
            has_cv: false,
            acid_vel_amount: None,
        }
    }

    /// Strikes `node` with `ctx`, set to `settings` first.
    fn strike(node: &mut NoiseNode, settings: NoiseModule, ctx: &TriggerCtx) {
        *node.target() = settings;
        let mut shared = TriggerState {
            resonator_banks: &mut [],
            next_res_bank: 0,
        };
        node.on_trigger(ctx, &mut shared);
    }

    /// The next `frames` of `node`, its settings gliding as a voice glides them.
    fn run(node: &mut NoiseNode, frames: usize) -> Vec<f64> {
        let glide = one_pole_coeff_ms(cadence_dsp::smooth::GLIDE_MS, SR);
        let bank = SampleBank::default();
        (0..frames)
            .map(|_| {
                node.smooth_step(glide);
                node.control_tick(SR);
                let mut ctx = ProcessCtx {
                    sample_rate: SR,
                    bpm: Bpm::DEFAULT,
                    note_pitch: 60.0,
                    rack_tune: 0.0,
                    velocity: 1.0,
                    zone_pan: 0.0,
                    control_tick: true,
                    use_fallback_gate: false,
                    fallback_env: 1.0,
                    bank: &bank,
                    preview: None,
                    resonator_banks: &mut [],
                };
                node.process(&NodeInputs::default(), &mut ctx)[0]
            })
            .collect()
    }

    fn settings(highpass_hz: f32, lowpass_hz: f32) -> NoiseModule {
        NoiseModule {
            color: NoiseColor::Pink,
            highpass_hz,
            lowpass_hz,
            level: 0.5,
        }
    }

    #[test]
    fn a_noise_filter_is_out_of_the_path_only_at_the_end_of_its_range() {
        // At both ends, what is heard is the generator the note's seed gives.
        let mut gen = NoiseGen::new(mix_seed(9, 1), SR);
        let raw: Vec<f64> = (0..4_800)
            .map(|_| gen.next_sample(NoiseColor::Pink) * 0.5)
            .collect();
        let mut node = NoiseNode::new(settings(20.0, 20_000.0), SR);
        strike(&mut node, settings(20.0, 20_000.0), &note(9, false, false));
        assert!(run(&mut node, 4_800) == raw);
        // A hair inside either end, the filter is heard.
        for (hp, lp) in [(20.001, 20_000.0), (20.0, 19_999.0)] {
            let mut node = NoiseNode::new(settings(hp, lp), SR);
            strike(&mut node, settings(hp, lp), &note(9, false, false));
            let heard = run(&mut node, 4_800);
            let apart = heard.iter().zip(&raw).map(|(a, b)| (a - b).abs());
            assert!(apart.fold(0.0, f64::max) > 1e-4, "{hp} {lp}");
        }
    }

    #[test]
    fn a_noise_filter_comes_into_the_path_as_though_it_had_never_left() {
        // A low-pass out of the path at the top and one a hair under it, and a high-pass
        // out of it at the bottom and one a hair over it, each pair swept to 1 kHz by a
        // note that carries on: once in, the two of a pair are as one.
        let swept = |from: NoiseModule, to: NoiseModule| {
            let mut node = NoiseNode::new(from, SR);
            strike(&mut node, from, &note(9, false, false));
            run(&mut node, 4_800);
            strike(&mut node, to, &note(9, true, true));
            run(&mut node, 480)
        };
        let out = settings(20.0, 20_000.0);
        let pairs = [
            (settings(20.0, 19_999.999), settings(20.0, 1_000.0)),
            (settings(20.001, 20_000.0), settings(1_000.0, 20_000.0)),
        ];
        for (kept, to) in pairs {
            let (left, stayed) = (swept(out, to), swept(kept, to));
            for (n, (a, b)) in left.iter().zip(&stayed).enumerate() {
                assert!(
                    (a - b).abs() < 1e-6,
                    "to {to:?}, frame {n}: {a} against {b}"
                );
            }
        }
    }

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
