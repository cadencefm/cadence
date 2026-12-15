//! Where a zone's sound leaves its voice: a level, the note's velocity, a place between
//! left and right, and a width.
//!
//! Nothing here changes the sound but those: there is no filter and no ceiling, so what
//! comes in goes out scaled by its gain, its velocity and its place, sample for sample,
//! at any level. It is placed by [`pan_mono_equal_power_f64`], the constant-power law of
//! a mixing console's pan pot: each side 3 dB down at the centre, all of it on one side
//! at an end, and the same power wherever it sits.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::gain::{pan_mono_equal_power_f64, stereo_ms_decode_f64, stereo_ms_encode_f64};
use cadence_dsp::level::db_to_lin;
use cadence_dsp::smooth::smooth_step;
use cadence_sound::instrument::{OutModule, OUT_MAX_GAIN_DB, OUT_MIN_GAIN_DB};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct OutNode {
    current: OutModule,
    target: OutModule,
    has_cv: bool,
    cached_gain_db_bits: u32,
    cached_gain_lin: f64,
    cached_pan_bits: u64,
    cached_pan: [f64; 2],
}

impl Default for OutNode {
    fn default() -> Self {
        Self::new(OutModule::default())
    }
}

impl OutNode {
    #[inline]
    pub(super) fn new(params: OutModule) -> Self {
        let pan = sanitize_clamp(f64::from(params.pan), -1.0, 1.0, 0.0);
        let gain_db = sanitize_clamp(params.gain_db, OUT_MIN_GAIN_DB, OUT_MAX_GAIN_DB, 0.0);
        Self {
            current: params,
            target: params,
            has_cv: false,
            cached_gain_db_bits: gain_db.to_bits(),
            cached_gain_lin: db_to_lin(f64::from(gain_db)),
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
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step(&mut self.current.gain_db, self.target.gain_db, s32);
        smooth_step(&mut self.current.pan, self.target.pan, s32);
        smooth_step(&mut self.current.spread, self.target.spread, s32);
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
        let spread = sanitize_clamp(f64::from(out_p.spread), 0.0, 1.0, 0.0);
        if spread > 0.0 {
            let [mid, side] = stereo_ms_encode_f64(sig);
            sig = stereo_ms_decode_f64(mid, side * (1.0 + spread));
        }
        let gain_db = sanitize_clamp(out_p.gain_db, OUT_MIN_GAIN_DB, OUT_MAX_GAIN_DB, 0.0);
        let gain_db_bits = gain_db.to_bits();
        if gain_db_bits != self.cached_gain_db_bits {
            self.cached_gain_db_bits = gain_db_bits;
            self.cached_gain_lin = db_to_lin(f64::from(gain_db));
        }
        let gain = self.cached_gain_lin * ctx.velocity;
        let eff_pan = sanitize_clamp(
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
        [sig[0] * gain * pl, sig[1] * gain * pr]
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        build_zone, cable, dft_power, m, module, of, sample, sample_key, sampler, sounding, spec,
        start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::{ModularVoice, Struck, VoiceStart};
    use cadence_dsp::gain::{pan_mono_equal_power_f64, stereo_ms_encode_f64};
    use cadence_dsp::level::db_to_lin;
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
            velocity: Struck::new(1.0),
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
        let expected_gain = db_to_lin(12.0);
        let expected_center_peak = expected_gain * std::f64::consts::FRAC_1_SQRT_2;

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

        // To one side the near side is as loud as at the centre, and the far side is silent.
        let (hard_l, hard_r, _, buf_hard) = run_case(12.0, -1.0);
        assert!(
            (hard_l - expected_gain).abs() < 0.02 && hard_r < 1e-6,
            "hard-left +12 dB expected L~{expected_gain:.4} R=0, got L={hard_l:.4} R={hard_r:.4}"
        );
        let hard_h1 = dft_power(&buf_hard, 440.0, sr);
        let hard_h3 = dft_power(&buf_hard, 1_320.0, sr);
        assert!(
            hard_h3 < hard_h1 * 1e-6,
            "hard-left +12 dB must stay linear: h1={hard_h1}, h3={hard_h3}"
        );
    }

    /// A steady level from a sampler through an output set so, struck at `velocity`:
    /// every frame of the first fifth of a second.
    fn steady(level: f32, out: OutModule, velocity: f32) -> Vec<[f32; 2]> {
        let sr = 48_000.0_f64;
        let frames = 48_000usize;
        let held: Box<[f32]> = vec![level; frames].into_boxed_slice();
        let bank = SampleBank::from([(sample_key(1, 1, 1), sample(sr as u32, held, None))]);
        let zone = build_zone(
            vec![
                module(
                    1,
                    "Steady",
                    sampler(
                        Some("./steady.wav"),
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
                module(2, "Out", ModuleKind::Out(out)),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let struck = VoiceStart {
            velocity: Struck::new(velocity),
            ..start(60, None)
        };
        let mut voice = sounding(&spec(&zone, sr, 120.0), struck);
        (0..9_600).map(|_| voice.next_frame(of(&bank))).collect()
    }

    /// An output set hard to the left, where the law passes the left side whole.
    fn hard_left() -> OutModule {
        OutModule {
            pan: -1.0,
            ..OutModule::default()
        }
    }

    #[test]
    fn at_no_gain_and_a_full_velocity_what_comes_in_goes_out_scaled_by_its_place_alone() {
        // A level that never moves is the hardest thing to pass: a filter would let it
        // fall away, and a ceiling would hold a loud one down.
        for level in [0.25_f32, 1.0, 6.0, -6.0] {
            let out = steady(level, hard_left(), 1.0);
            assert!(
                out.iter().all(|&frame| frame == [level, 0.0]),
                "a level of {level} left as {:?} and then {:?}",
                out[0],
                out[out.len() - 1]
            );

            let centred = steady(level, OutModule::default(), 1.0);
            let each = (f64::from(level) * std::f64::consts::FRAC_1_SQRT_2) as f32;
            assert!(
                centred.iter().all(|&frame| frame == centred[0])
                    && (centred[0][0] - each).abs() <= 1e-6 * level.abs()
                    && centred[0][0] == centred[0][1],
                "a level of {level} left the centre as {:?}, not {each} a side",
                centred[0]
            );
        }
    }

    #[test]
    fn the_velocity_of_a_note_and_the_gain_scale_what_goes_out_and_nothing_else_does() {
        let half = steady(0.5, hard_left(), 0.5);
        assert!(half.iter().all(|&frame| frame == [0.25, 0.0]));

        let lifted = OutModule {
            gain_db: 12.0,
            ..hard_left()
        };
        let by = db_to_lin(12.0_f64) as f32;
        let loud = steady(2.0, lifted, 1.0);
        assert!(loud.iter().all(|frame| (frame[0] - 2.0 * by).abs() < 1e-5));
        assert!(loud.iter().all(|frame| frame[1] == 0.0));
    }

    #[test]
    fn panning_a_mono_source_keeps_its_power() {
        let pans = [-1.0_f32, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0];
        for &pan in &pans {
            let placed = OutModule {
                pan,
                ..OutModule::default()
            };
            let [left, right] = pan_mono_equal_power_f64(f64::from(pan));
            let out = steady(0.5, placed, 1.0);
            let last = out[out.len() - 1];
            let (l, r) = (f64::from(last[0]), f64::from(last[1]));
            assert!(
                (l - 0.5 * left).abs() < 1e-6 && (r - 0.5 * right).abs() < 1e-6,
                "pan={pan}: {last:?} is not the law's [{left}, {right}] of a half"
            );
            assert!(
                (l * l + r * r - 0.25).abs() < 1e-6,
                "pan={pan}: the power of {last:?} is not that of a half"
            );
        }
    }

    #[test]
    fn panning_a_stereo_source_scales_each_channel_by_the_law_and_folds_nothing() {
        // Two different tones, one to a side: each is scaled by its own side of the
        // law, and neither is folded into the other.
        let (_, centre_l, centre_r, _, _) = measure_stereo(0.0, 0.0);
        for pan in [-1.0_f32, -0.5, 0.5, 1.0] {
            let (_, l, r, _, _) = measure_stereo(pan, 0.0);
            let [left, right] = pan_mono_equal_power_f64(f64::from(pan));
            // At the centre each side has half its power.
            assert!(
                (l - centre_l * 2.0 * left * left).abs() < 1e-6
                    && (r - centre_r * 2.0 * right * right).abs() < 1e-6,
                "pan={pan}: powers {l}, {r} from {centre_l}, {centre_r}"
            );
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
