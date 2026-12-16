//! Lo-Fi bit-depth quantizer and sample-rate decimator voice node.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::lofi::{LoFiProcessor, LOFI_MAX_RATE_HZ, LOFI_MIN_RATE_HZ};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::smooth::{LogSmoother, Pace, Smooth};
use cadence_sound::instrument::{LoFiModule, ModuleParam};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct LoFiNode {
    bits: Smooth<f32>,
    mix: Smooth<f32>,
    target: LoFiModule,
    proc: LoFiProcessor,
    rate: LogSmoother,
}

impl LoFiNode {
    #[inline]
    pub(super) fn new(params: LoFiModule, sample_rate: f64) -> Self {
        Self {
            bits: Smooth::new(params.bits),
            mix: Smooth::new(params.mix),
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
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        match param {
            ModuleParam::Bits => self.bits.aim(self.target.bits, pace),
            ModuleParam::Mix => self.mix.aim(self.target.mix, pace),
            ModuleParam::SampleRateHz => self.rate.aim(f64::from(self.target.rate_hz), pace),
            _ => {}
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let lofi = self.target;
        if ctx.taking_over {
            self.sync_targets(Pace::Glide);
            return;
        }
        self.bits.snap(lofi.bits);
        self.mix.snap(lofi.mix);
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
        self.bits.step(s32);
        self.mix.step(s32);
        self.rate.step(s64);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        self.proc.process_stereo(
            inputs.in_audio,
            self.bits.current(),
            self.rate.current() as f32,
            self.mix.current(),
        )
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.proc.quiet()
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        adjust, build_zone, cable, dft_power, module, of, sounding, spec, start,
    };
    use cadence_dsp::env::{EnvMode, TriggerMode};
    use cadence_dsp::osc::Waveform;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        EnvModule, InPort, LoFiModule, ModuleKind, OutModule, PitchTracking, VcaModule, VcoModule,
    };

    #[test]
    fn two_bits_at_four_kilohertz_crush_a_sine_into_steps_with_an_image() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // LoFi quantizer: 2-bit / 4 kHz clock produces stepped quantized output vs dry mix=0.
        let lofi_zone = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 300.0,
                        level: 0.9,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "LoFi",
                    ModuleKind::LoFi(LoFiModule {
                        bits: 2.0,
                        rate_hz: 4_000.0,
                        mix: 1.0,
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 3, InPort::In, 1.0),
            ],
        );
        let mut vl = sounding(sr, &spec(&lofi_zone, 120.0), start(60, None));
        let mut dry_zone = lofi_zone.clone();
        adjust(&mut dry_zone, 2, |kind| {
            if let ModuleKind::LoFi(lf) = kind {
                lf.mix = 0.0;
            }
        });

        let mut vdry = sounding(sr, &spec(&dry_zone, 120.0), start(60, None));
        let mut diff_energy = 0.0;
        let mut lofi_buf = Vec::with_capacity(4800);
        let mut dry_buf = Vec::with_capacity(4800);
        for i in 0..6400 {
            let l = vl.next_frame(of(&bank));
            let d = vdry.next_frame(of(&bank));
            assert!(l[0].is_finite());
            if i >= 1600 {
                diff_energy += f64::from(l[0] - d[0]).powi(2);
                lofi_buf.push(f64::from(l[0]));
                dry_buf.push(f64::from(d[0]));
            }
        }
        assert!(
            diff_energy > 5.0,
            "LoFi 2-bit/4kHz must audibly crush signal: {diff_energy}"
        );
        // Strong odd harmonic 3*300 = 900 Hz from bit quantization + 4000-300 = 3700 Hz ZOH alias!
        let lofi_h3 = dft_power(&lofi_buf, 900.0, sr);
        let dry_h3 = dft_power(&dry_buf, 900.0, sr);
        let lofi_alias = dft_power(&lofi_buf, 3_700.0, sr);
        assert!(
            lofi_h3 > dry_h3 * 1e6 && lofi_h3 > 5e-5,
            "2-bit quantization must generate strong 3rd harmonic: lofi_h3={lofi_h3}, dry_h3={dry_h3}"
        );
        assert!(
            lofi_alias > 1e-4,
            "4 kHz sample-rate hold must generate 3700 Hz alias image: {lofi_alias}"
        );
    }

    #[test]
    fn above_48_khz_the_hold_rate_is_continuous_below_its_top_and_out_of_the_path_at_it() {
        let sr = 96_000.0;
        let bank = SampleBank::default();
        let make_lofi = |rate_hz: f32, mix: f32| {
            build_zone(
                vec![
                    module(
                        1,
                        "VCO",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 1_500.0,
                            level: 0.8,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "LoFi",
                        ModuleKind::LoFi(LoFiModule {
                            bits: 24.0,
                            rate_hz,
                            mix,
                        }),
                    ),
                    module(3, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    cable(1, 1, 2, InPort::In, 1.0),
                    cable(2, 2, 3, InPort::In, 1.0),
                ],
            )
        };
        // At 96 kHz, 47_998 Hz and 47_999 Hz decimate continuously, and at 48_000 Hz, the
        //    top of its range, the rate reduction is out of the path: what is heard is dry.
        let z_47998 = make_lofi(47_998.0, 1.0);
        let z_47999 = make_lofi(47_999.0, 1.0);
        let z_48000 = make_lofi(48_000.0, 1.0);
        let z_dry = make_lofi(48_000.0, 0.0);
        let mut v_98 = sounding(sr, &spec(&z_47998, 120.0), start(60, None));
        let mut v_99 = sounding(sr, &spec(&z_47999, 120.0), start(60, None));
        let mut v_48 = sounding(sr, &spec(&z_48000, 120.0), start(60, None));
        let mut v_dry = sounding(sr, &spec(&z_dry, 120.0), start(60, None));
        let mut edge_diff = 0.0_f64;
        let mut top_diff = 0.0_f64;
        for _ in 0..64 {
            let a = f64::from(v_98.next_frame(of(&bank))[0]);
            let b = f64::from(v_99.next_frame(of(&bank))[0]);
            let c = f64::from(v_48.next_frame(of(&bank))[0]);
            let d = f64::from(v_dry.next_frame(of(&bank))[0]);
            edge_diff += (a - b).abs();
            top_diff += (c - d).abs();
        }
        assert!(
            edge_diff < 1e-5,
            "LoFiNode at 96 kHz must stay continuous across 47_999 Hz (edge_diff={edge_diff:.6})"
        );
        assert_eq!(
            top_diff, 0.0,
            "LoFiNode at 96 kHz / 48_000 Hz is out of the path (top_diff={top_diff:.6})"
        );
    }

    #[test]
    fn a_held_sample_after_a_closed_vca_settles_so_the_voice_ends() {
        let bank = SampleBank::default();
        // Post-VCA LoFiNode with a slow 500 Hz clock holds its ZOH register past voice gate-off
        //    and reports quiet so the voice retires cleanly once zero is latched.
        let z_tail = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Saw,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 220.0,
                        level: 0.9,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.0,
                        decay_ms: 5.0,
                        sustain: 0.0,
                        release_ms: 5.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..EnvModule::default()
                    }),
                ),
                module(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(
                    4,
                    "LoFi",
                    ModuleKind::LoFi(LoFiModule {
                        bits: 12.0,
                        rate_hz: 500.0,
                        mix: 1.0,
                    }),
                ),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 3, InPort::In, 1.0),
                cable(2, 2, 3, InPort::Cv, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        );
        let mut v_tail = sounding(48_000.0, &spec(&z_tail, 120.0), start(60, Some(240)));
        let mut elapsed = 0usize;
        while v_tail.is_active() && elapsed < 24_000 {
            let _ = v_tail.next_frame(of(&bank));
            elapsed += 1;
        }
        assert!(
            !v_tail.is_active(),
            "post-VCA LoFiNode voice must retire cleanly once ZOH register settles to zero"
        );
    }
}
