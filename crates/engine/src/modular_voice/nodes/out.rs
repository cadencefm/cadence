//! Terminal zone output voice node with CV gate, Mid/Side spread, DC blocker,
//! constant-power (`-3.01 dB` center) voice/zone panner, and transparent `+12.04 dBFS`
//! anti-blowup safety guard (`voice_guard_f64`).
//!
//! Pans with [`pan_mono_equal_power_f64`], the law [`cadence_dsp::gain`] gives a voice
//! and its zone: stereo power is constant (`L² + R² == 1.0`) across `[-1.0, 1.0]` for
//! mono and stereo voices alike.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::DcBlocker;
use cadence_dsp::gain::{pan_mono_equal_power_f64, stereo_ms_decode_f64, stereo_ms_encode_f64};
use cadence_dsp::math::{db_to_lin_f64, sanitize_clamp_f32, sanitize_clamp_f64, smooth_step_f32};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::saturate::voice_guard_f64;
use cadence_sound::instrument::{OutModule, OUT_MAX_GAIN_DB, OUT_MIN_GAIN_DB};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct OutNode {
    current: OutModule,
    target: OutModule,
    dc_blocker: DcBlocker,
    has_cv: bool,
    cached_gain_db_bits: u32,
    cached_gain_lin: f64,
    cached_pan_bits: u64,
    cached_pan: [f64; 2],
}

impl Default for OutNode {
    fn default() -> Self {
        Self::new(OutModule::default(), 48_000.0)
    }
}

impl OutNode {
    #[inline]
    pub(super) fn new(params: OutModule, sample_rate: f64) -> Self {
        let pan = sanitize_clamp_f64(f64::from(params.pan), -1.0, 1.0, 0.0);
        let gain_db = sanitize_clamp_f32(params.gain_db, OUT_MIN_GAIN_DB, OUT_MAX_GAIN_DB, 0.0);
        Self {
            current: params,
            target: params,
            dc_blocker: DcBlocker::new(sample_rate),
            has_cv: false,
            cached_gain_db_bits: gain_db.to_bits(),
            cached_gain_lin: db_to_lin_f64(f64::from(gain_db)),
            cached_pan_bits: pan.to_bits(),
            cached_pan: pan_mono_equal_power_f64(pan),
        }
    }
}

impl VoiceModule for OutNode {
    type Settings = OutModule;

    #[inline]
    fn target(&mut self) -> &mut OutModule {
        &mut self.target
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        if !ctx.carrying_on {
            self.current = self.target;
        }
        if ctx.taking_over {
            self.dc_blocker.set_sample_rate(ctx.sample_rate);
            self.has_cv = ctx.has_cv;
            return;
        }
        self.dc_blocker = DcBlocker::new(ctx.sample_rate);
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f32(&mut self.current.gain_db, self.target.gain_db, s32);
        smooth_step_f32(&mut self.current.pan, self.target.pan, s32);
        smooth_step_f32(&mut self.current.spread, self.target.spread, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let out_p = self.current;
        let mut sig = inputs.in_audio;
        if self.has_cv {
            sig = [sig[0] * inputs.cv_stereo[0], sig[1] * inputs.cv_stereo[1]];
        }
        if ctx.use_fallback_gate {
            sig = [sig[0] * ctx.fallback_env, sig[1] * ctx.fallback_env];
        }
        let spread = sanitize_clamp_f64(f64::from(out_p.spread), 0.0, 1.0, 0.0);
        if spread > 0.0 {
            let [mid, side] = stereo_ms_encode_f64(sig);
            sig = stereo_ms_decode_f64(mid, side * (1.0 + spread));
        }
        let centered = self.dc_blocker.process_stereo(sig);
        let gain_db = sanitize_clamp_f32(out_p.gain_db, OUT_MIN_GAIN_DB, OUT_MAX_GAIN_DB, 0.0);
        let gain_db_bits = gain_db.to_bits();
        if gain_db_bits != self.cached_gain_db_bits {
            self.cached_gain_db_bits = gain_db_bits;
            self.cached_gain_lin = db_to_lin_f64(f64::from(gain_db));
        }
        let gain = self.cached_gain_lin * ctx.velocity;
        let eff_pan = sanitize_clamp_f64(
            f64::from(out_p.pan) + f64::from(ctx.zone_pan),
            -1.0,
            1.0,
            0.0,
        );
        let pan_bits = eff_pan.to_bits();
        if pan_bits != self.cached_pan_bits {
            self.cached_pan_bits = pan_bits;
            self.cached_pan = pan_mono_equal_power_f64(eff_pan);
        }
        let [pl, pr] = self.cached_pan;
        [
            voice_guard_f64(centered[0] * gain * pl),
            voice_guard_f64(centered[1] * gain * pr),
        ]
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.dc_blocker.quiet_for_voice_retire()
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        build_zone, cable, dft_power, m, module, of, sample, sample_key, sampler, sounding, spec,
        start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::{ModularVoice, VoiceStart};
    use cadence_dsp::gain::{pan_mono_equal_power_f64, stereo_ms_encode_f64};
    use cadence_dsp::math::db_to_lin_f64;
    use cadence_dsp::osc::Waveform;
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        InPort, ModuleKind, OutModule, PitchTracking, SamplerParams, VcoModule, OUT_MAX_GAIN_DB,
        OUT_MIN_GAIN_DB,
    };
    use std::f64::consts::TAU;

    /// Plays a looped stereo sample, a 300 Hz sine on the left and a 500 Hz cosine of the
    /// same level on the right, through an output set so. Gives the power of both sides
    /// together, of the left and of the right, and the level of the mid and of the side.
    fn measure_stereo(pan: f32, spread: f32) -> (f64, f64, f64, f64, f64) {
        let sr = 48_000.0_f64;
        let warmup = 4_800usize;
        let measure = 4_800usize;
        let frames = 14_400usize;
        let left: Box<[f32]> = (0..frames)
            .map(|i| (TAU * 300.0 * i as f64 / sr).sin() as f32 * 0.8)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let right: Box<[f32]> = (0..frames)
            .map(|i| (TAU * 500.0 * i as f64 / sr).cos() as f32 * 0.8)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let stereo_sample = sample(sr as u32, left, Some(right));
        let stereo_bank = SampleBank::from([(sample_key(1, 1, 1), stereo_sample)]);
        let zone = build_zone(
            vec![
                module(
                    1,
                    "StereoSmp",
                    sampler(
                        Some("./stereo_test.wav"),
                        SamplerParams {
                            root_midi: 60,
                            sample_end: frames,
                            one_shot: false,
                            loop_mode: SampleLoopMode::Forward,
                            loop_start: 0,
                            loop_end: frames,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(
                    2,
                    "Out",
                    ModuleKind::Out(OutModule {
                        gain_db: 0.0,
                        pan,
                        spread,
                    }),
                ),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let mut voice = sounding(&spec(&zone, sr, 120.0), start(60, None));
        let (mut l_sq, mut r_sq, mut mid_sq, mut side_sq) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        for i in 0..(warmup + measure) {
            let f = voice.next_frame(of(&stereo_bank));
            if i >= warmup {
                let l = f64::from(f[0]);
                let r = f64::from(f[1]);
                l_sq += l * l;
                r_sq += r * r;
                let [m, s] = stereo_ms_encode_f64([l, r]);
                mid_sq += m * m;
                side_sq += s * s;
            }
        }
        let n = measure as f64;
        (
            (l_sq + r_sq) / n,
            l_sq / n,
            r_sq / n,
            (mid_sq / n).sqrt(),
            (side_sq / n).sqrt(),
        )
    }

    /// The peak of a half-level sine through an output whose gain is set to `gain_db` past
    /// what a dial would allow, between staging the note and starting it.
    fn peak_at_gain(gain_db: f32) -> f32 {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let z = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 220.0,
                        level: 0.5,
                        ..VcoModule::default()
                    }),
                ),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let g = z.graph().compiled();
        let mut v = ModularVoice::idle(sr);
        let staged = v.stage(&spec(&z, sr, 120.0));
        let out_slot = g.slot_for_module(m(2)).expect("Out module slot");
        if let ModuleNode::Out(node) = &mut staged.voice.nodes[out_slot] {
            node.target.gain_db = gain_db;
        } else {
            panic!("expected OutNode at slot {out_slot}");
        }
        staged.start(start(60, None));
        let mut peak = 0.0_f32;
        for i in 0..4800 {
            let f = v.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if i >= 2400 {
                peak = peak.max(f[0].abs());
            }
        }
        peak
    }

    #[test]
    fn twelve_decibels_of_gain_reach_the_bus_unclipped() {
        let sr = 48_000.0_f64;
        let bank = SampleBank::default();
        let make_zone = |gain_db: f32, pan: f32| {
            build_zone(
                vec![
                    module(
                        1,
                        "Sine",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 440.0,
                            level: 1.0,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "Out",
                        ModuleKind::Out(OutModule {
                            gain_db,
                            pan,
                            spread: 0.0,
                        }),
                    ),
                ],
                vec![cable(1, 1, 2, InPort::In, 1.0)],
            )
        };

        let full_vel = VoiceStart {
            velocity: 1.0,
            ..start(69, None)
        };
        let warmup = 4_800usize;
        let measure = 4_800usize;

        let run_case = |gain_db: f32, pan: f32| -> (f64, f64, f64, Vec<f64>) {
            let zone = make_zone(gain_db, pan);
            let mut voice = sounding(&spec(&zone, sr, 120.0), full_vel);
            let mut peak_l = 0.0_f64;
            let mut peak_r = 0.0_f64;
            let mut sq_l = 0.0_f64;
            let mut buf_l = Vec::with_capacity(measure);
            for i in 0..(warmup + measure) {
                let f = voice.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
                if i >= warmup {
                    let l = f64::from(f[0]);
                    let r = f64::from(f[1]);
                    peak_l = peak_l.max(l.abs());
                    peak_r = peak_r.max(r.abs());
                    sq_l += l * l;
                    buf_l.push(l);
                }
            }
            (peak_l, peak_r, (sq_l / measure as f64).sqrt(), buf_l)
        };

        let (_, _, rms_0, _) = run_case(0.0, 0.0);
        let (peak_12_l, peak_12_r, rms_12, buf_12) = run_case(12.0, 0.0);
        let expected_gain = db_to_lin_f64(12.0);
        let expected_center_peak = expected_gain * pan_mono_equal_power_f64(0.0)[0];

        assert!(
            peak_12_l > 2.5 && peak_12_r > 2.5,
            "Out.gain_db=+12 dB must flow > 2.5 linear unclipped into float bus: L={peak_12_l}, R={peak_12_r}"
        );
        assert!(
            (peak_12_l - expected_center_peak).abs() < 0.02
                && (peak_12_r - expected_center_peak).abs() < 0.02,
            "center +12 dB peak expected ~{expected_center_peak:.4}, got L={peak_12_l:.4}, R={peak_12_r:.4}"
        );
        assert!(
            (rms_12 / rms_0 - expected_gain).abs() < 0.01,
            "RMS ratio expected db_to_lin(12.0)={expected_gain:.4}, got {:.4}",
            rms_12 / rms_0
        );
        let h1 = dft_power(&buf_12, 440.0, sr);
        let h3 = dft_power(&buf_12, 1_320.0, sr);
        assert!(
            h3 < h1 * 1e-6,
            "Out.gain_db=+12 dB must stay linear with zero clipping harmonics: h1={h1}, h3={h3}"
        );

        // Hard-left pan at +12 dB peaks near 3.981 (< VOICE_GUARD_KNEE = 4.0) — still completely linear.
        let (hard_l, hard_r, _, buf_hard) = run_case(12.0, -1.0);
        assert!(
            (hard_l - expected_gain).abs() < 0.02 && hard_r < 1e-6,
            "hard-left +12 dB expected L~{expected_gain:.4} R=0, got L={hard_l:.4} R={hard_r:.4}"
        );
        let hard_h1 = dft_power(&buf_hard, 440.0, sr);
        let hard_h3 = dft_power(&buf_hard, 1_320.0, sr);
        assert!(
            hard_h3 < hard_h1 * 1e-6,
            "hard-left +12 dB (< 4.0 knee) must stay linear: h1={hard_h1}, h3={hard_h3}"
        );
    }

    #[test]
    fn panning_a_mono_source_keeps_its_power() {
        let sr = 48_000.0_f64;
        let empty_bank = SampleBank::default();
        let pans = [-1.0_f32, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0];
        let warmup = 4_800usize;
        let measure = 4_800usize; // exact integer cycles for 300 Hz, 440 Hz, and 500 Hz at 48 kHz

        // Mono VCO source panned across [-1.0, 1.0].
        let measure_mono = |pan: f32| -> (f64, f64, f64) {
            let zone = build_zone(
                vec![
                    module(
                        1,
                        "Sine",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 440.0,
                            level: 0.8,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "Out",
                        ModuleKind::Out(OutModule {
                            gain_db: 0.0,
                            pan,
                            spread: 0.0,
                        }),
                    ),
                ],
                vec![cable(1, 1, 2, InPort::In, 1.0)],
            );
            let mut voice = sounding(&spec(&zone, sr, 120.0), start(69, None));
            let (mut l_sq, mut r_sq) = (0.0_f64, 0.0_f64);
            for i in 0..(warmup + measure) {
                let f = voice.next_frame(of(&empty_bank));
                if i >= warmup {
                    l_sq += f64::from(f[0]).powi(2);
                    r_sq += f64::from(f[1]).powi(2);
                }
            }
            (
                (l_sq + r_sq) / measure as f64,
                l_sq / measure as f64,
                r_sq / measure as f64,
            )
        };

        let (mono_center_p, mono_center_l, mono_center_r) = measure_mono(0.0);
        assert!((mono_center_l - mono_center_r).abs() < 1e-6);
        for &pan in &pans {
            let (p, pl, pr) = measure_mono(pan);
            let diff_db = 10.0 * (p / mono_center_p).log10();
            assert!(
                diff_db.abs() < 0.05,
                "mono pan={pan}: stereo power drifted {diff_db:+.4} dB from center"
            );
            if pan == -1.0 {
                assert!(pr < 1e-10 && pl > 0.1);
            } else if pan == 1.0 {
                assert!(pl < 1e-10 && pr > 0.1);
            }
        }
    }

    #[test]
    fn panning_a_stereo_source_keeps_its_power() {
        let pans = [-1.0_f32, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0];
        // Uncorrelated equal-RMS stereo source (L = sin 300 Hz, R = cos 500 Hz) panned across [-1.0, 1.0].
        let (st_center_p, _, _, _, _) = measure_stereo(0.0, 0.0);
        for &pan in &pans {
            let (p, pl, pr, _, _) = measure_stereo(pan, 0.0);
            let diff_db = 10.0 * (p / st_center_p).log10();
            assert!(
                diff_db.abs() < 0.05,
                "stereo pan={pan}: stereo power drifted {diff_db:+.4} dB from center"
            );
            if pan == -1.0 {
                assert!(pr < 1e-10 && pl > 0.1);
            } else if pan == 1.0 {
                assert!(pl < 1e-10 && pr > 0.1);
            }
        }
    }

    #[test]
    fn full_spread_keeps_the_mid_and_doubles_the_side() {
        let (_, _, _, mid_0, side_0) = measure_stereo(0.0, 0.0);
        // Out.spread = 1.0 preserves Mid and doubles Side via stereo_ms_encode/decode_f64.
        let (_, _, _, mid_1, side_1) = measure_stereo(0.0, 1.0);
        assert!(
            (mid_1 / mid_0 - 1.0).abs() < 1e-3,
            "Out.spread=1.0 must preserve Mid: mid_0={mid_0}, mid_1={mid_1}"
        );
        assert!(
            (side_1 / side_0 - 2.0).abs() < 1e-3,
            "Out.spread=1.0 must double Side: side_0={side_0}, side_1={side_1}"
        );
    }

    #[test]
    fn gain_past_either_bound_plays_as_the_bound() {
        let peak_max = peak_at_gain(OUT_MAX_GAIN_DB);
        let peak_over = peak_at_gain(OUT_MAX_GAIN_DB + 40.0);
        let peak_min = peak_at_gain(OUT_MIN_GAIN_DB);
        let peak_under = peak_at_gain(OUT_MIN_GAIN_DB - 40.0);

        assert!(
            (peak_over - peak_max).abs() < 1e-5,
            "gain_db above OUT_MAX_GAIN_DB must clamp to max ({peak_over} vs {peak_max})"
        );
        assert!(
            (peak_under - peak_min).abs() < 1e-5,
            "gain_db below OUT_MIN_GAIN_DB must clamp to min ({peak_under} vs {peak_min})"
        );
    }

    #[test]
    fn a_gain_that_is_not_a_number_plays_as_unity() {
        let peak_zero = peak_at_gain(0.0);
        let peak_nan = peak_at_gain(f32::NAN);
        assert!(
            (peak_nan - peak_zero).abs() < 1e-5,
            "NaN gain_db must sanitize to 0.0 dB ({peak_nan} vs {peak_zero})"
        );
    }
}
