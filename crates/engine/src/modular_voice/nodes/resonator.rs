//! A resonator: a bank of ringing modes that the voice keeps for it and it sets as its
//! pitch and settings move.

use super::{
    resolve_tracked_pitch_hz, Lent, NodeInputs, ProcessCtx, TrackedPitch, TriggerCtx, TriggerState,
    VoiceModule,
};
use cadence_dsp::rate::NYQUIST_SAFE_RATIO;
use cadence_dsp::resonator::{
    ModalResonator, ResonatorMode, RESONATOR_MAX_DECAY_MS, RESONATOR_MAX_HZ,
    RESONATOR_MIN_DECAY_MS, RESONATOR_MIN_HZ, RESONATOR_RETUNE_LEAST, RESONATOR_RETUNE_SHARE,
};
use cadence_dsp::smooth::{LogSmoother, Pace, Smooth};
use cadence_sound::instrument::{
    ModuleKindTag, ModuleParam, ResonatorModule, MAX_RESONATORS_PER_ZONE,
};

/// What a bank was last set to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Applied {
    mode: ResonatorMode,
    f0_hz: f64,
    structure: f32,
    decay_ms: f32,
    brightness: f32,
    position: f32,
}

impl Applied {
    /// Whether `wanted` is far enough from this to be worth setting the bank again.
    #[inline]
    fn is_stale_for(&self, wanted: &Self) -> bool {
        let moved = |was: f64, now: f64| {
            (now - was).abs() > (was.abs() * RESONATOR_RETUNE_SHARE).max(RESONATOR_RETUNE_LEAST)
        };
        let turned = |was: f32, now: f32| f64::from((now - was).abs()) > RESONATOR_RETUNE_SHARE;
        self.mode != wanted.mode
            || moved(self.f0_hz, wanted.f0_hz)
            || turned(self.structure, wanted.structure)
            || moved(f64::from(self.decay_ms), f64::from(wanted.decay_ms))
            || turned(self.brightness, wanted.brightness)
            || turned(self.position, wanted.position)
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct ResonatorNode {
    current: ResonatorModule,
    target: ResonatorModule,
    tune_semitones: Smooth<f32>,
    fine_cents: Smooth<f32>,
    structure: Smooth<f32>,
    brightness_val: Smooth<f32>,
    position: Smooth<f32>,
    mix: Smooth<f32>,
    bank_idx: u8,
    fixed_hz: LogSmoother,
    decay: LogSmoother,
    has_cv: bool,
    /// What its bank is set to, or nothing while the bank is to be set whatever it holds.
    applied: Option<Applied>,
    /// The range and rest of its brightness, which a cable moves within.
    brightness: Lent,
}

impl ResonatorNode {
    #[inline]
    pub(super) fn new(params: ResonatorModule) -> Self {
        Self {
            current: params,
            target: params,
            tune_semitones: Smooth::new(params.tune_semitones),
            fine_cents: Smooth::new(params.fine_cents),
            structure: Smooth::new(params.structure),
            brightness_val: Smooth::new(params.brightness),
            position: Smooth::new(params.position),
            mix: Smooth::new(params.mix),
            bank_idx: 0,
            fixed_hz: LogSmoother::new(f64::from(params.fixed_hz), 20.0),
            decay: LogSmoother::new_clamped(
                f64::from(params.decay_ms),
                f64::from(RESONATOR_MIN_DECAY_MS),
                f64::from(RESONATOR_MAX_DECAY_MS),
            ),
            has_cv: false,
            applied: None,
            brightness: Lent::of(ModuleKindTag::Resonator, ModuleParam::Brightness),
        }
    }
}

impl VoiceModule for ResonatorNode {
    type Settings = ResonatorModule;

    #[inline]
    fn target(&mut self) -> &mut ResonatorModule {
        &mut self.target
    }

    #[inline]
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        match param {
            ModuleParam::Tune => self.tune_semitones.aim(self.target.tune_semitones, pace),
            ModuleParam::Fine => self.fine_cents.aim(self.target.fine_cents, pace),
            ModuleParam::FixedHz => self.fixed_hz.aim(f64::from(self.target.fixed_hz), pace),
            ModuleParam::Structure => self.structure.aim(self.target.structure, pace),
            ModuleParam::ResonatorDecay => self.decay.aim(f64::from(self.target.decay_ms), pace),
            ModuleParam::Brightness => self.brightness_val.aim(self.target.brightness, pace),
            ModuleParam::Position => self.position.aim(self.target.position, pace),
            ModuleParam::Mix => self.mix.aim(self.target.mix, pace),
            _ => {}
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>) {
        let res = self.target;
        if ctx.taking_over {
            self.current.mode = res.mode;
            self.current.pitch_tracking = res.pitch_tracking;
            let bidx = usize::from(self.bank_idx);
            state.next_res_bank = state.next_res_bank.max(bidx + 1);
            self.has_cv = ctx.has_cv;
            self.sync_targets(Pace::Glide);
            if !ctx.carrying_on {
                self.applied = None;
            }
            return;
        }
        self.current = res;
        self.tune_semitones.snap(res.tune_semitones);
        self.fine_cents.snap(res.fine_cents);
        self.structure.snap(res.structure);
        self.brightness_val.snap(res.brightness);
        self.position.snap(res.position);
        self.mix.snap(res.mix);

        let bank_idx = state
            .next_res_bank
            .min(MAX_RESONATORS_PER_ZONE.saturating_sub(1));
        state.next_res_bank += 1;
        if let Some(bank) = state.resonator_banks.get_mut(bank_idx) {
            bank.reset(ctx.sample_rate);
        }
        self.bank_idx = bank_idx as u8;
        self.fixed_hz = LogSmoother::new(f64::from(res.fixed_hz), 20.0);
        self.decay = LogSmoother::new_clamped(
            f64::from(res.decay_ms),
            f64::from(RESONATOR_MIN_DECAY_MS),
            f64::from(RESONATOR_MAX_DECAY_MS),
        );
        self.has_cv = ctx.has_cv;
        self.applied = None;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        self.current.tune_semitones = self.tune_semitones.step(s32);
        self.current.fine_cents = self.fine_cents.step(s32);
        self.current.fixed_hz = self.fixed_hz.step(s64) as f32;
        self.current.structure = self.structure.step(s32);
        self.current.decay_ms = self.decay.step(s64) as f32;
        self.current.brightness = self.brightness_val.step(s32);
        self.current.position = self.position.step(s32);
        self.current.mix = self.mix.step(s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let res = self.current;
        if let Some(bank) = ctx.resonator_banks.get_mut(usize::from(self.bank_idx)) {
            if self.applied.is_none() || ctx.control_tick {
                let sr = ctx.sample_rate;
                let max_hz = (sr * NYQUIST_SAFE_RATIO).min(f64::from(RESONATOR_MAX_HZ));
                let base_hz = resolve_tracked_pitch_hz(
                    TrackedPitch {
                        mode: res.pitch_tracking,
                        fixed_hz: self.fixed_hz.current(),
                        note_pitch: ctx.note_pitch,
                        rack_tune: ctx.rack_tune,
                        tune_semitones: f64::from(res.tune_semitones),
                        fine_cents: res.fine_cents,
                        pitch_cv: inputs.pitch_cv,
                    },
                    f64::from(RESONATOR_MIN_HZ),
                    max_hz,
                    440.0,
                );
                let eff_bright = if self.has_cv {
                    let moved = f64::from(res.brightness) + inputs.cv_mono();
                    self.brightness.hold(moved) as f32
                } else {
                    res.brightness
                };
                let wanted = Applied {
                    mode: res.mode,
                    f0_hz: base_hz,
                    structure: res.structure,
                    decay_ms: self.decay.current() as f32,
                    brightness: eff_bright,
                    position: res.position,
                };
                if self
                    .applied
                    .is_none_or(|applied| applied.is_stale_for(&wanted))
                {
                    bank.set_parameters(
                        wanted.mode,
                        wanted.f0_hz,
                        wanted.structure,
                        wanted.decay_ms,
                        wanted.brightness,
                        wanted.position,
                    );
                    self.applied = Some(wanted);
                }
            }
            bank.process_stereo(inputs.in_audio, f64::from(res.mix))
        } else {
            inputs.in_audio
        }
    }

    #[inline]
    fn is_tail_quiet(&self, resonator_banks: &[ModalResonator]) -> bool {
        resonator_banks
            .get(usize::from(self.bank_idx))
            .is_none_or(ModalResonator::quiet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brightness_moved_by_a_cable_is_held_to_the_range_sound_lends_and_rests_where_it_does() {
        let brightness = Lent::of(ModuleKindTag::Resonator, ModuleParam::Brightness);
        assert_eq!(brightness.hold(1.4), 1.0);
        assert_eq!(brightness.hold(-0.3), 0.0);
        assert_eq!(brightness.hold(0.3), 0.3);
        assert!((brightness.hold(f64::NAN) - 0.65).abs() < 1e-6);
    }
    use crate::modular_voice::fixture::{build_zone, cable, m, module, of, sounding, spec, start};
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::ModularVoice;
    use cadence_dsp::env::{EnvMode, TriggerMode};
    use cadence_dsp::noise::NoiseColor;
    use cadence_dsp::rate::NYQUIST_SAFE_RATIO;
    use cadence_dsp::resonator::{ResonatorMode, RESONATOR_MAX_HZ};
    use cadence_dsp::saturate::DriveMode;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        DriveModule, EnvModule, InPort, LfoModule, LfoShape, ModuleKind, NoiseModule, OutModule,
        PitchTracking, ResonatorModule, VcaModule,
    };
    use cadence_testkit::heap_probe::assert_no_heap_operations;
    use std::f64::consts::TAU;

    /// What the bank of a voice's resonator was last set to.
    fn applied(voice: &ModularVoice, slot: usize) -> Option<Applied> {
        match &voice.nodes[slot] {
            ModuleNode::Resonator(res) => res.applied,
            _ => panic!("expected ResonatorNode"),
        }
    }

    /// Plays 512 frames of a voice without the heap. Gives the pitch its resonator's bank
    /// is left at, and how many of the frames set the bank.
    fn pinned(mut voice: Box<ModularVoice>, slot: usize) -> (f64, u32) {
        let bank = SampleBank::default();
        let mut times_set = 0;
        assert_no_heap_operations(|| {
            for _ in 0..512 {
                let before = applied(&voice, slot);
                let f = voice.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
                times_set += u32::from(applied(&voice, slot) != before);
            }
        });
        let f0_hz = applied(&voice, slot).map_or(0.0, |applied| applied.f0_hz);
        (f0_hz, times_set)
    }

    #[test]
    fn a_struck_string_rings_at_the_note_without_the_heap() {
        let sr = 48_000.0;
        let bank = SampleBank::default();

        // Struck String resonator: 12 ms noise burst -> Chromatic String at A4 (MIDI 69 = 440 Hz) -> Out.
        let string_zone = build_zone(
            vec![
                module(
                    1,
                    "Stick",
                    ModuleKind::Noise(NoiseModule {
                        color: NoiseColor::White,
                        highpass_hz: 200.0,
                        lowpass_hz: 12_000.0,
                        level: 1.0,
                    }),
                ),
                module(
                    2,
                    "Stick Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 0.2,
                        decay_ms: 12.0,
                        sustain: 0.0,
                        release_ms: 5.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..EnvModule::default()
                    }),
                ),
                module(3, "Exc VCA", ModuleKind::Vca(VcaModule::default())),
                module(
                    4,
                    "String Res",
                    ModuleKind::Resonator(ResonatorModule {
                        mode: ResonatorMode::String,
                        pitch_tracking: PitchTracking::Chromatic,
                        structure: 0.0,
                        decay_ms: 300.0,
                        brightness: 0.5,
                        position: 0.25,
                        mix: 1.0,
                        ..ResonatorModule::default()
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
        let mut vs = sounding(sr, &spec(&string_zone, 120.0), start(69, Some(2000)));

        // Measure 440 Hz vs off-harmonic 330 Hz after stick burst has decayed (40..120 ms).
        let mut mag_440 = (0.0_f64, 0.0_f64);
        let mut mag_330 = (0.0_f64, 0.0_f64);
        assert_no_heap_operations(|| {
            for i in 0..8000 {
                let f = vs.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
                if i >= 2000 {
                    let s = f64::from(f[0]);
                    let a440 = TAU * 440.0 * (i as f64) / sr;
                    let a330 = TAU * 330.0 * (i as f64) / sr;
                    mag_440.0 += s * a440.cos();
                    mag_440.1 += s * a440.sin();
                    mag_330.0 += s * a330.cos();
                    mag_330.1 += s * a330.sin();
                }
            }
        });
        let e440 = mag_440.0.hypot(mag_440.1);
        let e330 = mag_330.0.hypot(mag_330.1);
        assert!(
            e440 > e330 * 5.0 && e440 > 1.0,
            "struck A4 String resonator must ring strongly at 440 Hz (440={e440:.2} vs 330={e330:.2})"
        );
        // Voice must remain active well past the 12 ms exciter while the 300 ms resonator rings out.
        assert!(
            vs.is_active(),
            "voice must keep ringing during resonator tail"
        );
    }

    #[test]
    fn a_plate_fed_back_through_a_drive_stays_within_full_scale_without_the_heap() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // Nonlinear z-1 feedback Plate cymbal (`Resonator -> Drive(Tape) -> Vca(Env) -> Resonator.In`).
        let plate_zone = build_zone(
            vec![
                module(
                    1,
                    "Stick",
                    ModuleKind::Noise(NoiseModule {
                        color: NoiseColor::White,
                        highpass_hz: 1500.0,
                        lowpass_hz: 16_000.0,
                        level: 1.0,
                    }),
                ),
                module(
                    2,
                    "Exc Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 0.2,
                        decay_ms: 40.0,
                        sustain: 0.0,
                        release_ms: 10.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..EnvModule::default()
                    }),
                ),
                module(3, "Exc VCA", ModuleKind::Vca(VcaModule::default())),
                module(
                    4,
                    "Bronze Plate",
                    ModuleKind::Resonator(ResonatorModule {
                        mode: ResonatorMode::Plate,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 620.0,
                        structure: 0.5,
                        decay_ms: 450.0,
                        brightness: 0.9,
                        position: 0.8,
                        mix: 1.0,
                        ..ResonatorModule::default()
                    }),
                ),
                module(
                    5,
                    "Plate NL",
                    ModuleKind::Drive(DriveModule {
                        mode: DriveMode::Tape,
                        drive: 0.75,
                        tone_hz: 15_000.0,
                        ..DriveModule::default()
                    }),
                ),
                module(6, "FB VCA", ModuleKind::Vca(VcaModule::default())),
                module(7, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 3, InPort::In, 1.0),
                cable(2, 2, 3, InPort::Cv, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
                cable(5, 5, 6, InPort::In, 0.45),
                cable(6, 2, 6, InPort::Cv, 1.0),
                cable(7, 6, 4, InPort::In, 1.0), // z-1 nonlinear plate feedback!
                cable(8, 4, 7, InPort::In, 1.0),
            ],
        );
        let gp = plate_zone.graph().compiled();
        assert!(
            gp.cables().iter().any(|c| c.feedback),
            "expected z-1 feedback edge"
        );
        let mut vp = sounding(sr, &spec(&plate_zone, 120.0), start(44, None));
        let mut peak = 0.0_f32;
        assert_no_heap_operations(|| {
            for _ in 0..48_000 {
                let f = vp.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite() && f[0].abs() <= 1.0);
                peak = peak.max(f[0].abs());
            }
        });
        assert!(
            peak > 0.05,
            "nonlinear plate crash must produce audible signal (peak={peak})"
        );
    }

    #[test]
    fn pitch_cv_past_the_ceiling_pins_the_bank_there_and_sets_it_once() {
        let make_zone = |pitch_tracking: PitchTracking, fixed_hz: f32| {
            build_zone(
                vec![
                    module(1, "Noise", ModuleKind::Noise(NoiseModule::default())),
                    module(
                        2,
                        "PitchLfo",
                        ModuleKind::Lfo(LfoModule {
                            shape: LfoShape::Sine,
                            rate_hz: 12.0,
                            retrigger: true,
                            bipolar: false,
                            ..LfoModule::default()
                        }),
                    ),
                    module(
                        3,
                        "Res",
                        ModuleKind::Resonator(ResonatorModule {
                            mode: ResonatorMode::String,
                            pitch_tracking,
                            fixed_hz,
                            decay_ms: 250.0,
                            brightness: 0.5,
                            mix: 1.0,
                            ..ResonatorModule::default()
                        }),
                    ),
                    module(4, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    cable(1, 1, 3, InPort::In, 1.0),
                    cable(2, 2, 3, InPort::PitchCv, 48.0), // sweeps +0..+48 st above base!
                    cable(3, 3, 4, InPort::In, 1.0),
                ],
            )
        };

        let chrom_zone = make_zone(PitchTracking::Chromatic, 440.0);
        let fixed_zone = make_zone(PitchTracking::Fixed, RESONATOR_MAX_HZ);
        let g_chrom = chrom_zone.graph().compiled();
        let g_fixed = fixed_zone.graph().compiled();
        let res_slot_c = g_chrom.slot_for_module(m(3)).unwrap();
        let res_slot_f = g_fixed.slot_for_module(m(3)).unwrap();

        for sr in [8_000.0_f64, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let expected_ceiling = (sr * NYQUIST_SAFE_RATIO).min(f64::from(RESONATOR_MAX_HZ));

            // Chromatic MIDI 127 (~12.54 kHz) + sweeping +0..+48 st PitchCv stays pinned at ceiling.
            let vc = sounding(sr, &spec(&chrom_zone, 120.0), start(127, None));
            let (f0_hz, times_set) = pinned(vc, res_slot_c);
            assert!(
                (f0_hz - expected_ceiling).abs() < 1e-6,
                "sr={sr}: chromatic f0_hz={f0_hz} != {expected_ceiling}"
            );
            assert_eq!(
                times_set, 1,
                "sr={sr}: high PitchCv above {expected_ceiling} Hz must not set the bank over and over"
            );

            // Fixed 12 kHz + sweeping +0..+48 st PitchCv stays pinned at ceiling.
            let vf = sounding(sr, &spec(&fixed_zone, 120.0), start(60, None));
            let (f0_hz, times_set) = pinned(vf, res_slot_f);
            assert!(
                (f0_hz - expected_ceiling).abs() < 1e-6,
                "sr={sr}: fixed f0_hz={f0_hz} != {expected_ceiling}"
            );
            assert_eq!(
                times_set, 1,
                "sr={sr}: fixed high PitchCv above {expected_ceiling} Hz must not set the bank over and over"
            );
        }
    }
}
