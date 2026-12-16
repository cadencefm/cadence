//! Bandlimited PolyBLEP/PolyBLAMP VCO voice node with unison and 2x oversampled through-zero FM.

use super::{
    resolve_tracked_pitch_hz, tracked_pitch_arg, tracked_pitch_arg_to_hz, Lent, NodeInputs,
    ProcessCtx, TrackedPitch, TriggerCtx, TriggerState, VoiceModule,
};
use cadence_dsp::noise::{mix_seed, XorShift32};
use cadence_dsp::osc::{
    phase_wrap, step_vco_bank, step_vco_bank_fm_2x, unison_gain_comp, unison_offsets,
    VcoStepParams, MAX_UNISON,
};
use cadence_dsp::rate::NYQUIST_SAFE_RATIO;
use cadence_dsp::saturate::Halfband2x;
use cadence_dsp::smooth::{LogSmoother, Pace, Smooth};
use cadence_sound::instrument::{ModuleKindTag, ModuleParam, PitchTracking, VcoModule};

const VCO_MIN_HZ: f64 = 0.01;
const VCO_FALLBACK_HZ: f64 = 440.0;

/// Irregular phase offsets for unison copies `1..MAX_UNISON` so zero-detune
/// unison never cancels the fundamental.
const UNISON_PHASE_OFFSETS: [f64; MAX_UNISON - 1] = [0.071, 0.223, 0.467, 0.823, 0.341, 0.659];

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct VcoNode {
    current: VcoModule,
    target: VcoModule,
    tune_semitones: Smooth<f32>,
    fine_cents: Smooth<f32>,
    pw: Smooth<f32>,
    level: Smooth<f32>,
    unison_detune_cents: Smooth<f32>,
    unison_width: Smooth<f32>,
    phases: [f64; MAX_UNISON],
    fm_os: Halfband2x,
    prev_fm_2x: f64,
    unison_ratios: [f64; MAX_UNISON],
    unison_pan: [[f64; 2]; MAX_UNISON],
    fixed_hz: LogSmoother,
    has_fm_in: bool,
    cached_unison_key: (u8, u32, u32),
    cached_pitch_key: (PitchTracking, u64, u64, u64),
    cached_base_hz: f64,
    /// The range and rest of its pulse width, which a cable moves within.
    pulse_width: Lent,
}

impl VcoNode {
    #[inline]
    pub(super) fn new(params: VcoModule) -> Self {
        let mut node = Self {
            current: params,
            target: params,
            tune_semitones: Smooth::new(params.tune_semitones),
            fine_cents: Smooth::new(params.fine_cents),
            pw: Smooth::new(params.pulse_width),
            level: Smooth::new(params.level),
            unison_detune_cents: Smooth::new(params.unison_detune_cents),
            unison_width: Smooth::new(params.unison_width),
            phases: [0.0; MAX_UNISON],
            fm_os: Halfband2x::new(),
            prev_fm_2x: 0.0,
            unison_ratios: [1.0; MAX_UNISON],
            unison_pan: [[1.0; 2]; MAX_UNISON],
            fixed_hz: LogSmoother::new(f64::from(params.fixed_hz), 20.0),
            has_fm_in: false,
            cached_unison_key: (0, u32::MAX, u32::MAX),
            cached_pitch_key: (PitchTracking::Chromatic, u64::MAX, u64::MAX, u64::MAX),
            cached_base_hz: 440.0,
            pulse_width: Lent::of(ModuleKindTag::Vco, ModuleParam::PulseWidth),
        };
        node.update_unison();
        node
    }

    fn compute_fresh_phases(vco: VcoModule, ctx: &TriggerCtx) -> [f64; MAX_UNISON] {
        let mut seed = XorShift32::new(mix_seed(ctx.base_seed, u32::from(ctx.module.get())));
        let mut unison_seed = XorShift32::new(
            ctx.base_seed.wrapping_add(0x69a4_2b17).wrapping_add(
                u32::from(ctx.module.get())
                    .wrapping_mul(cadence_dsp::noise::SECONDARY_WEYL_SALT_32),
            ),
        );
        let phase0_deg = phase_wrap(f64::from(vco.phase_deg) / 360.0);
        let base_hz = resolve_tracked_pitch_hz(
            TrackedPitch {
                mode: vco.pitch_tracking,
                fixed_hz: f64::from(vco.fixed_hz),
                note_pitch: ctx.target_note_pitch,
                rack_tune: ctx.target_rack_tune,
                tune_semitones: f64::from(vco.tune_semitones),
                fine_cents: vco.fine_cents,
                pitch_cv: 0.0,
            },
            VCO_MIN_HZ,
            ctx.sample_rate * NYQUIST_SAFE_RATIO,
            VCO_FALLBACK_HZ,
        );
        let p0 = if ctx.phase_reset {
            phase0_deg
        } else {
            phase_wrap(ctx.clock * base_hz + phase0_deg + seed.next_bipolar_f64() * 0.5)
        };
        let mut phases = [p0; MAX_UNISON];
        // The first copy starts where the oscillator does, and each other where its
        // offset puts it.
        for (phase, &offset) in phases.iter_mut().skip(1).zip(&UNISON_PHASE_OFFSETS) {
            *phase = if ctx.phase_reset {
                phase_wrap(p0 + offset)
            } else {
                phase_wrap(p0 + offset + unison_seed.next_bipolar_f64() * 0.13)
            };
        }
        phases
    }

    #[inline]
    fn update_unison(&mut self) {
        let count_u8 = self.current.unison_voices;
        let key = (
            count_u8,
            self.current.unison_detune_cents.to_bits(),
            self.current.unison_width.to_bits(),
        );
        if key == self.cached_unison_key {
            return;
        }
        self.cached_unison_key = key;
        let count = usize::from(count_u8);
        let offsets = unison_offsets(
            count,
            self.current.unison_detune_cents,
            self.current.unison_width,
        );
        let copies = self
            .unison_ratios
            .iter_mut()
            .zip(self.unison_pan.iter_mut());
        for ((ratio, pan), off) in copies.zip(&offsets).take(count) {
            *ratio = off.detune_ratio;
            *pan = off.pan;
        }
    }
}

impl VoiceModule for VcoNode {
    type Settings = VcoModule;

    #[inline]
    fn target(&mut self) -> &mut VcoModule {
        &mut self.target
    }

    #[inline]
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        match param {
            ModuleParam::Tune => self.tune_semitones.aim(self.target.tune_semitones, pace),
            ModuleParam::Fine => self.fine_cents.aim(self.target.fine_cents, pace),
            ModuleParam::PulseWidth => self.pw.aim(self.target.pulse_width, pace),
            ModuleParam::Level => self.level.aim(self.target.level, pace),
            ModuleParam::UnisonDetune => self
                .unison_detune_cents
                .aim(self.target.unison_detune_cents, pace),
            ModuleParam::UnisonWidth => self.unison_width.aim(self.target.unison_width, pace),
            ModuleParam::FixedHz => self.fixed_hz.aim(f64::from(self.target.fixed_hz), pace),
            _ => {}
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let target = self.target;
        if ctx.taking_over {
            self.current.waveform = target.waveform;
            self.current.phase_deg = target.phase_deg;
            self.current.pitch_tracking = target.pitch_tracking;
            self.current.unison_voices = target.unison_voices;
            self.sync_targets(Pace::Glide);
        } else {
            self.current = target;
            self.tune_semitones.snap(target.tune_semitones);
            self.fine_cents.snap(target.fine_cents);
            self.pw.snap(target.pulse_width);
            self.level.snap(target.level);
            self.unison_detune_cents.snap(target.unison_detune_cents);
            self.unison_width.snap(target.unison_width);
        }

        let keep_phase = ctx.taking_over && (ctx.carrying_on || !ctx.phase_reset);
        self.has_fm_in = ctx.has_fm_in;
        if !ctx.taking_over {
            self.phases = Self::compute_fresh_phases(target, ctx);
            self.fm_os = Halfband2x::new();
            self.prev_fm_2x = 0.0;
            self.fixed_hz = LogSmoother::new(f64::from(target.fixed_hz), 20.0);
        } else if !keep_phase {
            self.phases = Self::compute_fresh_phases(target, ctx);
            self.fm_os.reset();
            self.prev_fm_2x = 0.0;
        }
        self.update_unison();
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        self.current.tune_semitones = self.tune_semitones.step(s32);
        self.current.fine_cents = self.fine_cents.step(s32);
        self.current.pulse_width = self.pw.step(s32);
        self.current.level = self.level.step(s32);
        self.current.unison_detune_cents = self.unison_detune_cents.step(s32);
        self.current.unison_width = self.unison_width.step(s32);
        self.current.fixed_hz = self.fixed_hz.step(s64) as f32;
    }

    #[inline]
    fn control_tick(&mut self, _sample_rate: f64) {
        self.update_unison();
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let vco = self.current;
        let sr = ctx.sample_rate;
        let (pitch_arg, fixed_hz_val) = tracked_pitch_arg(TrackedPitch {
            mode: vco.pitch_tracking,
            fixed_hz: self.fixed_hz.current(),
            note_pitch: ctx.note_pitch,
            rack_tune: ctx.rack_tune,
            tune_semitones: f64::from(vco.tune_semitones),
            fine_cents: vco.fine_cents,
            pitch_cv: inputs.pitch_cv,
        });
        let pitch_key = (
            vco.pitch_tracking,
            pitch_arg.to_bits(),
            fixed_hz_val.to_bits(),
            sr.to_bits(),
        );
        if pitch_key != self.cached_pitch_key {
            self.cached_pitch_key = pitch_key;
            self.cached_base_hz = tracked_pitch_arg_to_hz(
                vco.pitch_tracking,
                pitch_arg,
                fixed_hz_val,
                VCO_MIN_HZ,
                sr * NYQUIST_SAFE_RATIO,
                VCO_FALLBACK_HZ,
            );
        }
        let base_hz = self.cached_base_hz;
        let pw = self
            .pulse_width
            .hold(f64::from(vco.pulse_width) + inputs.pw_cv);
        let unison_count = usize::from(vco.unison_voices);
        let level = f64::from(vco.level) * unison_gain_comp(unison_count);

        let step_params = VcoStepParams {
            waveform: vco.waveform,
            unison_count,
            base_hz,
            sample_rate: sr,
            pw,
            level,
        };
        if self.has_fm_in {
            step_vco_bank_fm_2x(
                step_params,
                &mut self.fm_os,
                &mut self.phases,
                &mut self.prev_fm_2x,
                &self.unison_ratios,
                &self.unison_pan,
                inputs.fm_cycles,
            )
        } else {
            step_vco_bank(
                step_params,
                &mut self.phases,
                &self.unison_ratios,
                &self.unison_pan,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        adjust, apart, build_zone, cable, default_synth_zone, dft_power,
        held_voice_following_an_edited_zone, module, of, sounding, spec, start, struck_as_held,
    };
    use crate::modular_voice::nodes::Lent;
    use cadence_dsp::osc::Waveform;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        EnvModule, InPort, ModuleKind, ModuleKindTag, ModuleParam, OutModule, PitchTracking,
        VcoModule, Zone,
    };

    #[test]
    fn a_pulse_width_moved_by_a_cable_is_held_to_the_range_sound_lends_and_rests_where_it_does() {
        let width = Lent::of(ModuleKindTag::Vco, ModuleParam::PulseWidth);
        assert!((width.hold(1.4) - 0.95).abs() < 1e-6);
        assert!((width.hold(-0.4) - 0.05).abs() < 1e-6);
        assert!((width.hold(0.3) - 0.3).abs() < 1e-6);
        assert!((width.hold(f64::NAN) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_pulse_width_a_cable_moves_past_an_end_of_its_range_is_heard_at_that_end() {
        // A 220 Hz pulse whose width an envelope open at once moves by `by`, against
        // one set where the width is held: 0.95 at the top and 0.05 at the bottom.
        let bank = SampleBank::default();
        let pulse = |width: f32, by: f32| {
            let zone = build_zone(
                vec![
                    module(
                        1,
                        "VCO",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Pulse,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 220.0,
                            pulse_width: width,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "Env",
                        ModuleKind::Env(EnvModule {
                            attack_ms: 0.1,
                            sustain: 1.0,
                            ..EnvModule::default()
                        }),
                    ),
                    module(3, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    cable(1, 1, 3, InPort::In, 1.0),
                    cable(2, 2, 1, InPort::PwCv, by),
                ],
            );
            let mut voice = sounding(48_000.0, &spec(&zone, 120.0), start(60, None));
            let heard: Vec<f32> = (0..4_800).map(|_| voice.next_frame(of(&bank))[0]).collect();
            heard
        };
        for (width, by, held) in [(0.9, 0.4, 0.95), (0.1, -0.4, 0.05)] {
            let (moved, set) = (pulse(width, by), pulse(held, 0.0));
            let apart = moved[480..]
                .iter()
                .zip(&set[480..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(apart < 1e-4, "{width} moved by {by}: {apart}");
        }
    }

    /// The default synth with one sine, its filter wide open and its envelope at full level.
    fn sine_through_an_open_filter() -> Zone {
        let mut zone = default_synth_zone();
        adjust(&mut zone, 1, |kind| {
            if let ModuleKind::Vco(vco) = kind {
                vco.waveform = Waveform::Sine;
                vco.level = 0.8;
                vco.unison_voices = 1;
                vco.unison_detune_cents = 40.0;
                vco.unison_width = 0.0;
            }
        });

        adjust(&mut zone, 2, |kind| {
            if let ModuleKind::Filter(flt) = kind {
                flt.cutoff_hz = 20_000.0;
                flt.resonance = 0.0;
                flt.drive = 0.0;
            }
        });

        adjust(&mut zone, 4, |kind| {
            if let ModuleKind::Env(env) = kind {
                env.attack_ms = 1.0;
                env.decay_ms = 1.0;
                env.sustain = 1.0;
            }
        });

        zone
    }

    #[test]
    fn a_vco_fed_back_into_its_own_fm_input_gains_harmonics_and_stays_near_its_level() {
        // Self-FM (`VCO -> VCO.FmIn` feedback edge) adds harmonics over pure sine and stays bounded.
        const LEVEL: f32 = 0.85;
        let pure_zone = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        level: LEVEL,
                        ..VcoModule::default()
                    }),
                ),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let mut self_fm_zone = pure_zone.clone();
        // Musical DX7 feedback regime (`amt = 0.25` -> ~0.83 rad feedback index -> rich saw-like harmonics).
        self_fm_zone
            .graph_mut()
            .add_cable(cable(2, 1, 1, InPort::FmIn, 0.25))
            .unwrap();
        let mut chaotic_fm_zone = pure_zone.clone();
        // Extreme chaotic self-FM (`amt = 0.85`) must remain strictly finite and bounded!
        chaotic_fm_zone
            .graph_mut()
            .add_cable(cable(2, 1, 1, InPort::FmIn, 0.85))
            .unwrap();

        let g_fm = self_fm_zone.graph().compiled();
        let g_chaos = chaotic_fm_zone.graph().compiled();
        assert!(g_fm.has_feedback());
        assert!(g_chaos.has_feedback());

        let bank = SampleBank::default();
        let mut v_pure = sounding(48_000.0, &spec(&pure_zone, 120.0), start(69, None));
        let mut v_fm = sounding(48_000.0, &spec(&self_fm_zone, 120.0), start(69, None));
        let mut v_chaos = sounding(48_000.0, &spec(&chaotic_fm_zone, 120.0), start(69, None));

        let mut pure_buf = Vec::with_capacity(4800);
        let mut fm_buf = Vec::with_capacity(4800);
        for i in 0..9600 {
            let p = v_pure.next_frame(of(&bank));
            let f = v_fm.next_frame(of(&bank));
            let c = v_chaos.next_frame(of(&bank));
            // A sine whose phase is pushed about is still a sine: it stays near its own
            // level, however wild the push. Twice the level leaves room for what the
            // filters around the push overshoot by.
            assert!(f[0].is_finite() && f[1].is_finite() && f[0].abs() <= 2.0 * LEVEL);
            assert!(c[0].is_finite() && c[1].is_finite() && c[0].abs() <= 2.0 * LEVEL);
            if i >= 4800 {
                pure_buf.push(f64::from(p[0]));
                fm_buf.push(f64::from(f[0]));
            }
        }
        let h2_pure = dft_power(&pure_buf, 880.0, 48_000.0);
        let h2_fm = dft_power(&fm_buf, 880.0, 48_000.0);
        assert!(
            h2_fm > h2_pure * 1000.0 && h2_fm > 1e-3,
            "z-1 self-FM must generate rich 2nd harmonic: pure={h2_pure}, fm={h2_fm}"
        );
    }

    #[test]
    fn audio_rate_fm_puts_sidebands_at_the_sum_and_the_difference() {
        let sr = 48_000.0;
        let bank = SampleBank::default();

        // Audio-rate 2x through-zero linear FM: 660 Hz Sine modulating 440 Hz Sine.
        let fm_zone = build_zone(
            vec![
                module(
                    1,
                    "Carrier",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 440.0,
                        level: 0.9,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "Mod",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 660.0,
                        level: 1.0,
                        ..VcoModule::default()
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 2, 1, InPort::FmIn, 0.55),
                cable(2, 1, 3, InPort::In, 1.0),
            ],
        );
        let mut v_fm = sounding(sr, &spec(&fm_zone, 120.0), start(60, None));
        let mut fm_samples = Vec::with_capacity(9600);
        for i in 0..14_400 {
            let f = v_fm.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[0].abs() <= 1.0);
            if i >= 4800 {
                fm_samples.push(f64::from(f[0]));
            }
        }
        // Sidebands at |440 - 660| = 220 Hz and 440 + 660 = 1100 Hz must be strong!
        let sb_lo = dft_power(&fm_samples, 220.0, sr);
        let sb_hi = dft_power(&fm_samples, 1100.0, sr);
        assert!(
            sb_lo > 1e-3 && sb_hi > 1e-3,
            "FM sidebands at 220 Hz ({sb_lo}) and 1100 Hz ({sb_hi}) must be prominent"
        );
    }

    #[test]
    fn unison_detune_puts_energy_beside_the_note() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let zone = sine_through_an_open_filter();

        // 7-voice unison produces detuned sidebands & stereo width when width=1.0, mono when width=0.0.
        let mut uni_zone = zone.clone();
        adjust(&mut uni_zone, 1, |kind| {
            if let ModuleKind::Vco(vco) = kind {
                vco.unison_voices = 7;
                vco.unison_detune_cents = 40.0;
                vco.unison_width = 1.0;
            }
        });

        let mut v_wide = sounding(sr, &spec(&uni_zone, 120.0), start(69, None));
        let mut wide_l = Vec::with_capacity(24_000);
        for i in 0..28_800 {
            let f = v_wide.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if i >= 4800 {
                wide_l.push(f64::from(f[0]));
            }
        }
        let lower_side = 440.0 * 2.0_f64.powf(-40.0 / 1200.0);
        assert!(
            dft_power(&wide_l, lower_side, sr) > 1e-4,
            "unison lower -40c sideband must be audible"
        );
    }

    #[test]
    fn unison_width_spreads_the_voices_across_the_stereo_field() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let zone = sine_through_an_open_filter();

        // 7-voice unison produces detuned sidebands & stereo width when width=1.0, mono when width=0.0.
        let mut uni_zone = zone.clone();
        adjust(&mut uni_zone, 1, |kind| {
            if let ModuleKind::Vco(vco) = kind {
                vco.unison_voices = 7;
                vco.unison_detune_cents = 40.0;
                vco.unison_width = 1.0;
            }
        });

        let mut v_wide = sounding(sr, &spec(&uni_zone, 120.0), start(69, None));
        let mut stereo_diff = 0.0;
        for _ in 0..28_800 {
            let f = v_wide.next_frame(of(&bank));
            stereo_diff += f64::from((f[0] - f[1]).abs());
        }
        assert!(
            stereo_diff > 100.0,
            "7-voice wide unison must produce stereo image"
        );

        adjust(&mut uni_zone, 1, |kind| {
            if let ModuleKind::Vco(vco) = kind {
                vco.unison_width = 0.0;
            }
        });

        let mut v_mono = sounding(sr, &spec(&uni_zone, 120.0), start(69, None));
        for _ in 0..4800 {
            let f = v_mono.next_frame(of(&bank));
            assert!(
                (f[0] - f[1]).abs() < 1e-6,
                "width=0 unison must stay centered mono"
            );
        }
    }

    #[test]
    fn a_waveform_written_to_the_zone_waits_for_the_next_note() {
        // The zone was given a pulse wave under a note struck on its saw: the note goes
        // on as the saw it was struck on.
        let heard_against = |waveform| {
            let mut struck = struck_as_held(waveform, 7_000.0, Some(0.75));
            apart(&mut held_voice_following_an_edited_zone(), &mut struck)
        };
        let saw = heard_against(Waveform::Saw);
        assert!(saw < 1e-3, "{saw}");
        let pulse = heard_against(Waveform::Pulse);
        assert!(pulse > 0.1, "{pulse}");
    }
}
