//! A voice's drive module: the drive stage, handed the amounts as the voice moves them.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::saturate::DriveStage;
use cadence_dsp::smooth::smooth_step;
use cadence_sound::instrument::DriveModule;

/// The amounts of a drive that a voice moves from frame to frame. What else a drive is
/// set to, its stage reaches itself.
#[derive(Clone, Copy, Debug)]
struct Amounts {
    drive: f32,
    asymmetry: f32,
    output_db: f32,
    mix: f32,
}

impl Amounts {
    #[inline]
    fn of(module: &DriveModule) -> Self {
        Self {
            drive: module.drive,
            asymmetry: module.asymmetry,
            output_db: module.output_db,
            mix: module.mix,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct DriveNode {
    target: DriveModule,
    /// The amounts as far as they have come towards the target's.
    reached: Amounts,
    stage: DriveStage,
}

impl DriveNode {
    #[inline]
    pub(super) fn new(params: DriveModule, sample_rate: f64) -> Self {
        Self {
            target: params,
            reached: Amounts::of(&params),
            stage: DriveStage::new(sample_rate, params.mode, params.tone_hz, params.block_dc),
        }
    }

    /// Points the stage at what the target sets.
    #[inline]
    fn set_stage(&mut self) {
        let set = self.target;
        self.stage.set(set.mode, set.tone_hz, set.block_dc);
    }
}

impl VoiceModule for DriveNode {
    type Settings = DriveModule;

    #[inline]
    fn target(&mut self) -> &mut DriveModule {
        &mut self.target
    }

    #[inline]
    fn sync_target_logs(&mut self) {
        self.set_stage();
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let set = self.target;
        if !ctx.carrying_on {
            self.reached = Amounts::of(&set);
        }
        if !ctx.taking_over || !self.stage.runs_at(ctx.sample_rate) {
            // A voice that starts from nothing holds no sound, and is where it is set.
            self.stage = DriveStage::new(ctx.sample_rate, set.mode, set.tone_hz, set.block_dc);
            return;
        }
        // One that takes over a sounding voice keeps the sound, and its stage reaches
        // the circuit, tone and DC block now set without a step in what is heard.
        self.set_stage();
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step(&mut self.reached.drive, self.target.drive, s32);
        smooth_step(&mut self.reached.asymmetry, self.target.asymmetry, s32);
        smooth_step(&mut self.reached.output_db, self.target.output_db, s32);
        smooth_step(&mut self.reached.mix, self.target.mix, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let at = self.reached;
        // What is patched into its control drives it harder or softer, and the stage
        // holds each amount to its range.
        self.stage.process(
            inputs.in_audio,
            f64::from(at.drive) + inputs.cv_mono(),
            f64::from(at.asymmetry),
            f64::from(at.output_db),
            f64::from(at.mix),
        )
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.stage.quiet()
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        adjust, build_zone, cable, dft_power, module, of, sounding, spec, start,
    };
    use cadence_dsp::level::lin_to_db;
    use cadence_dsp::osc::Waveform;
    use cadence_dsp::saturate::DriveMode;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        DriveModule, EnvModule, InPort, ModuleKind, OutModule, PitchTracking, VcoModule, VoiceMode,
    };

    #[test]
    fn asymmetry_gives_a_second_harmonic_and_an_offset_that_stays_unless_the_dc_block_is_set() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A hard clip driven gently, so that the rail asymmetry lowers clips one half of
        // the wave and leaves the other whole.
        let drv_zone = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 200.0,
                        level: 0.6,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "Drive",
                    ModuleKind::Drive(DriveModule {
                        mode: DriveMode::HardClip,
                        drive: 0.25,
                        asymmetry: 0.85,
                        block_dc: false,
                        tone_hz: 16_000.0,
                        output_db: 0.0,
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
        let with = |change: fn(&mut DriveModule)| {
            let mut zone = drv_zone.clone();
            adjust(&mut zone, 2, |kind| {
                if let ModuleKind::Drive(drive) = kind {
                    change(drive);
                }
            });
            let mut voice = sounding(&spec(&zone, sr, 120.0), start(60, None));
            // Two hundred and forty frames are one turn of the tone, so what is kept is
            // twenty whole turns of it.
            let mut kept = Vec::with_capacity(4_800);
            for i in 0..14_400 {
                let frame = voice.next_frame(of(&bank));
                if i >= 9_600 {
                    kept.push(f64::from(frame[0]));
                }
            }
            kept
        };
        let offset = |kept: &[f64]| kept.iter().sum::<f64>() / kept.len() as f64;
        let lopsided = with(|_| {});
        let even = with(|drive| drive.asymmetry = 0.0);
        let blocked = with(|drive| drive.block_dc = true);

        let h1 = dft_power(&lopsided, 200.0, sr);
        let h2 = dft_power(&lopsided, 400.0, sr);
        let h2_even = dft_power(&even, 400.0, sr);
        assert!(
            h2 > h1 * 0.005 && h2 > h2_even * 1000.0,
            "a second harmonic of {h2} beside a first of {h1}, and {h2_even} with no asymmetry"
        );
        assert!(
            offset(&even).abs() < 1e-4,
            "an even shape left {}",
            offset(&even)
        );
        let left = offset(&lopsided);
        assert!(left.abs() > 5e-3, "a lopsided shape left only {left}");
        let after = offset(&blocked);
        assert!(
            after.abs() < left.abs() / 50.0,
            "the block left {after} of {left}"
        );
        let h2_blocked = dft_power(&blocked, 400.0, sr);
        assert!(
            (h2_blocked / h2 - 1.0).abs() < 0.01,
            "the block changed the second harmonic from {h2} to {h2_blocked}"
        );
    }

    #[test]
    fn what_is_patched_into_a_drives_control_adds_to_how_hard_it_is_driven() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A tone through a drive set to `drive`, with an envelope that holds at its
        // top patched into the drive's control by `patched`.
        let zone = |drive: f32, patched: f32| {
            build_zone(
                vec![
                    module(
                        1,
                        "VCO",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 200.0,
                            level: 0.6,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "Drive",
                        ModuleKind::Drive(DriveModule {
                            mode: DriveMode::HardClip,
                            drive,
                            asymmetry: 0.0,
                            block_dc: false,
                            tone_hz: cadence_dsp::saturate::DRIVE_MAX_TONE_HZ,
                            output_db: 0.0,
                            mix: 1.0,
                        }),
                    ),
                    module(
                        3,
                        "Env",
                        ModuleKind::Env(EnvModule {
                            attack_ms: 0.2,
                            decay_ms: 1.0,
                            sustain: 1.0,
                            ..EnvModule::default()
                        }),
                    ),
                    module(4, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    cable(1, 1, 2, InPort::In, 1.0),
                    cable(2, 3, 2, InPort::Cv, patched),
                    cable(3, 2, 4, InPort::In, 1.0),
                ],
            )
        };
        // The level of what is heard once the envelope holds, in decibels.
        let level = |drive, patched| {
            let mut voice = sounding(&spec(&zone(drive, patched), sr, 120.0), start(60, None));
            let mut sum = 0.0;
            for i in 0..9_600 {
                let frame = voice.next_frame(of(&bank));
                if i >= 4_800 {
                    sum += f64::from(frame[0]) * f64::from(frame[0]);
                }
            }
            lin_to_db(sum / 4_800.0) / 2.0
        };
        let (none, some, all) = (level(0.0, 0.0), level(0.5, 0.0), level(1.0, 0.0));
        assert!(
            (some - none).abs() > 1.0 && (all - some).abs() > 1.0,
            "{none} {some} {all}"
        );
        // Patched in, it drives as one set that much harder does.
        assert!((level(0.0, 0.5) - some).abs() < 0.05, "{}", level(0.0, 0.5));
        assert!((level(0.2, 0.3) - some).abs() < 0.05, "{}", level(0.2, 0.3));
        // And no further than a drive goes, either way.
        assert!((level(0.5, 1.0) - all).abs() < 0.05, "{}", level(0.5, 1.0));
        assert!(
            (level(0.5, -1.0) - none).abs() < 0.05,
            "{}",
            level(0.5, -1.0)
        );
    }

    #[test]
    fn a_drive_puts_out_its_sound_at_the_level_it_is_set_to() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A tone through a drive that does not shape it, put out at `output_db`.
        let zone = |output_db: f32| {
            build_zone(
                vec![
                    module(
                        1,
                        "VCO",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 200.0,
                            level: 0.6,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "Drive",
                        ModuleKind::Drive(DriveModule {
                            mode: DriveMode::Tape,
                            drive: 0.0,
                            asymmetry: 0.0,
                            block_dc: false,
                            tone_hz: cadence_dsp::saturate::DRIVE_MAX_TONE_HZ,
                            output_db,
                            mix: 1.0,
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
        // The level of what is heard, in decibels.
        let level = |output_db| {
            let mut voice = sounding(&spec(&zone(output_db), sr, 120.0), start(60, None));
            let mut sum = 0.0;
            for i in 0..9_600 {
                let frame = voice.next_frame(of(&bank));
                if i >= 4_800 {
                    sum += f64::from(frame[0]) * f64::from(frame[0]);
                }
            }
            lin_to_db(sum / 4_800.0) / 2.0
        };
        let unity = level(0.0);
        for output_db in [-12.0_f32, -3.0, 6.0] {
            let heard = level(output_db) - unity;
            assert!(
                (heard - f64::from(output_db)).abs() < 0.05,
                "{output_db} dB came out {heard} dB from unity"
            );
        }
    }

    #[test]
    fn with_no_drive_and_the_tone_open_a_high_tone_passes_as_it_does_with_no_drive_module() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let tone = module(
            1,
            "VCO",
            ModuleKind::Vco(VcoModule {
                waveform: Waveform::Sine,
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz: 15_000.0,
                level: 0.5,
                ..VcoModule::default()
            }),
        );
        let through = build_zone(
            vec![
                tone.clone(),
                module(
                    2,
                    "Drive",
                    ModuleKind::Drive(DriveModule {
                        mode: DriveMode::HardClip,
                        drive: 0.0,
                        asymmetry: 0.0,
                        block_dc: false,
                        tone_hz: cadence_dsp::saturate::DRIVE_MAX_TONE_HZ,
                        output_db: 0.0,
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
        let straight = build_zone(
            vec![
                tone,
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 3, InPort::In, 1.0)],
        );
        let power = |zone| {
            let mut voice = sounding(&spec(zone, sr, 120.0), start(60, None));
            let mut sum = 0.0;
            for i in 0..9_600 {
                let frame = voice.next_frame(of(&bank));
                if i >= 4_800 {
                    sum += f64::from(frame[0]) * f64::from(frame[0]);
                }
            }
            sum
        };
        let change_db = lin_to_db(power(&through) / power(&straight)) / 2.0;
        assert!(
            change_db.abs() < 0.05,
            "a 15 kHz tone changed by {change_db} dB through a drive that is doing nothing"
        );
    }

    #[test]
    fn a_note_that_takes_over_a_sounding_voice_crosses_over_to_another_circuit() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A slow tone, driven hard, on a zone played one note at a time, whose notes
        // carry on from one another or do not, and whose oscillator keeps its phase.
        let zone = |mode, legato| {
            let mut zone = build_zone(
                vec![
                    module(
                        1,
                        "VCO",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: 20.0,
                            level: 0.6,
                            ..VcoModule::default()
                        }),
                    ),
                    module(
                        2,
                        "Drive",
                        ModuleKind::Drive(DriveModule {
                            mode,
                            drive: 0.9,
                            tone_hz: 18_000.0,
                            mix: 1.0,
                            ..DriveModule::default()
                        }),
                    ),
                    module(3, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    cable(1, 1, 2, InPort::In, 1.0),
                    cable(2, 2, 3, InPort::In, 1.0),
                ],
            );
            let voice = zone.playing().voice();
            zone.set_voice(
                voice
                    .with_voice_mode(VoiceMode::Mono)
                    .with_legato(legato)
                    .with_phase_reset(false),
            );
            zone
        };
        // The note is taken over where the tone is at its height, and the two circuits
        // are furthest apart.
        let until = 5_400;
        let run = |zone: &_, frames| {
            let mut voice = sounding(&spec(zone, sr, 120.0), start(60, None));
            let mut last = 0.0;
            for _ in 0..frames {
                last = voice.next_frame(of(&bank))[0];
            }
            (voice, last)
        };
        // The largest step from one frame to the next after a voice on one zone is
        // taken over by a note on another, and where it is heard to end.
        let taken = |from: &_, to: &_, legato| {
            let (mut voice, mut last) = run(from, until);
            voice
                .stage(&spec(to, sr, 120.0))
                .take_over(start(60, None), legato);
            let mut largest = 0.0_f32;
            for _ in 0..2_400 {
                let next = voice.next_frame(of(&bank))[0];
                largest = largest.max((next - last).abs());
                last = next;
            }
            (largest, last)
        };
        for legato in [true, false] {
            let (tape, fold) = (zone(DriveMode::Tape, legato), zone(DriveMode::Fold, legato));
            let apart = (run(&tape, until).1 - run(&fold, until).1).abs();
            assert!(apart > 0.1, "{apart}");
            // A note on the same circuit steps no more than the tone itself does.
            let (same, _) = taken(&tape, &tape, legato);
            assert!(same < apart * 0.02, "legato {legato}: {same} of {apart}");
            let (largest, last) = taken(&tape, &fold, legato);
            assert!(
                largest < apart * 0.2,
                "legato {legato}: {largest} of {apart}"
            );
            // And it has arrived: it sounds as a voice on that circuit all along does.
            let all_along = run(&fold, until + 2_400).1;
            assert!(
                (last - all_along).abs() < 1e-4,
                "legato {legato}: {last} {all_along}"
            );
        }
    }

    #[test]
    fn a_voice_taken_over_at_another_rate_cuts_its_tone_where_one_started_at_that_rate_does() {
        let bank = SampleBank::default();
        // A 6 kHz tone through a drive that only cuts it, two octaves above its tone.
        let zone = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 6_000.0,
                        level: 0.5,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "Drive",
                    ModuleKind::Drive(DriveModule {
                        drive: 0.0,
                        tone_hz: 1_500.0,
                        ..DriveModule::default()
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 3, InPort::In, 1.0),
            ],
        );
        let power = |voice: &mut crate::modular_voice::ModularVoice| {
            let mut sum = 0.0;
            for i in 0..19_200 {
                let frame = voice.next_frame(of(&bank));
                if i >= 9_600 {
                    sum += f64::from(frame[0]) * f64::from(frame[0]);
                }
            }
            sum
        };
        let mut started = sounding(&spec(&zone, 96_000.0, 120.0), start(60, None));
        let mut taken = sounding(&spec(&zone, 48_000.0, 120.0), start(60, None));
        for _ in 0..64 {
            let _ = taken.next_frame(of(&bank));
        }
        taken
            .stage(&spec(&zone, 96_000.0, 120.0))
            .take_over(start(62, None), true);
        // A low-pass left tuned for the other rate would sit an octave off, and pass
        // the tone some five decibels louder.
        let change_db = lin_to_db(power(&mut taken) / power(&mut started)) / 2.0;
        assert!(
            change_db.abs() < 0.1,
            "the tone came out {change_db} dB apart"
        );
    }

    #[test]
    fn a_parallel_mix_stays_in_phase_with_the_dry_signal_at_every_rate() {
        let bank = SampleBank::default();
        // High-frequency sine VCO (MIDI 119 ~= 7902 Hz, where unaligned oversampled dry/wet paths
        // would create a comb notch at 44.1/48 kHz) through DriveNode(drive=0.0, mix=0.5, tone_hz=18000 Hz)
        // must stay phase-aligned without a comb notch.
        let dry_zone = build_zone(
            vec![
                module(
                    1,
                    "Sine",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        ..VcoModule::default()
                    }),
                ),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let par_zone = build_zone(
            vec![
                module(
                    1,
                    "Sine",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "ParDrive",
                    ModuleKind::Drive(DriveModule {
                        mode: DriveMode::Tape,
                        drive: 0.0,
                        asymmetry: 0.0,
                        block_dc: false,
                        tone_hz: 18_000.0,
                        output_db: 0.0,
                        mix: 0.5,
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 3, InPort::In, 1.0),
            ],
        );

        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut v_dry = sounding(&spec(&dry_zone, sr, 120.0), start(119, None));
            let mut v_par = sounding(&spec(&par_zone, sr, 120.0), start(119, None));
            let warmup = (sr * 0.02) as usize;
            let measure = (sr * 0.02) as usize;
            let mut dry_sq = 0.0_f64;
            let mut par_sq = 0.0_f64;
            for i in 0..(warmup + measure) {
                let yd = v_dry.next_frame(of(&bank));
                let yp = v_par.next_frame(of(&bank));
                if i >= warmup {
                    dry_sq += f64::from(yd[0]).powi(2);
                    par_sq += f64::from(yp[0]).powi(2);
                }
            }
            let diff_db = lin_to_db((par_sq / dry_sq).sqrt());
            assert!(
                diff_db > -1.5 && diff_db < 0.25,
                "sr={sr}: parallel DriveNode combed 7.9 kHz sine to {diff_db:+.2} dB"
            );
        }
    }
}
