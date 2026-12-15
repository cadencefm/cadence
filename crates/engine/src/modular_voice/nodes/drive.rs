//! 2x oversampled multi-mode waveshaper voice node with asymmetry, DC blocker, and tone LPF.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::{DcBlocker, TptOnePoleLpf};
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::gain::mix_stereo;
use cadence_dsp::level::db_to_lin;
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::saturate::{
    shape_drive_oversampled_2x_coeffs, DriveMode, DriveShaperCoeffs, Halfband2x,
    Halfband2xDryAlign, DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB,
    DRIVE_MIN_TONE_HZ,
};
use cadence_dsp::smooth::{smooth_step, LogSmoother};
use cadence_sound::instrument::DriveModule;

/// A weight that is all or nothing.
#[inline]
fn weight(on: bool) -> f64 {
    if on {
        1.0
    } else {
        0.0
    }
}

/// Whether a tone setting is the top of its range, where the low-pass is out.
#[inline]
fn open(tone_hz: f32) -> bool {
    tone_hz >= DRIVE_MAX_TONE_HZ
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct DriveNode {
    current: DriveModule,
    target: DriveModule,
    os: Halfband2x,
    dry_align: Halfband2xDryAlign,
    tone_lpf: TptOnePoleLpf,
    /// How far the tone low-pass is out of the path: all the way at the top of the
    /// tone's range.
    tone_open: f64,
    dc_blocker: DcBlocker,
    /// How far the DC blocker is in the path, and where that is going: all the way
    /// while the shape is lopsided, which is when it leaves an offset behind.
    dc_block: f64,
    dc_block_target: f64,
    tone: LogSmoother,
    cached_shaper_key: (u64, u64, DriveMode),
    cached_shaper: DriveShaperCoeffs,
    cached_out_db_bits: u32,
    cached_out_gain: f64,
    cached_tone_key: (u64, u64),
}

impl DriveNode {
    #[inline]
    pub(super) fn new(params: DriveModule, sample_rate: f64) -> Self {
        let init_drive = sanitize_clamp(f64::from(params.drive), 0.0, 1.0, 0.0);
        let init_asym = sanitize_clamp(f64::from(params.asymmetry), -1.0, 1.0, 0.0);
        let clamped_db = sanitize_clamp(
            params.output_db,
            DRIVE_MIN_OUTPUT_DB,
            DRIVE_MAX_OUTPUT_DB,
            0.0,
        );
        let tone = LogSmoother::new_clamped(
            f64::from(params.tone_hz),
            f64::from(DRIVE_MIN_TONE_HZ),
            f64::from(DRIVE_MAX_TONE_HZ),
        );
        let shaper = DriveShaperCoeffs::new(init_drive, init_asym, params.mode);
        let tone_hz = tone.current();
        Self {
            current: params,
            target: params,
            os: Halfband2x::new(),
            dry_align: Halfband2xDryAlign::new(),
            tone_lpf: TptOnePoleLpf::new(sample_rate, tone_hz),
            dc_blocker: DcBlocker::new(sample_rate),
            cached_tone_key: (tone_hz.to_bits(), sample_rate.to_bits()),
            tone,
            cached_shaper_key: (init_drive.to_bits(), init_asym.to_bits(), params.mode),
            cached_shaper: shaper,
            tone_open: weight(open(params.tone_hz)),
            dc_block: weight(shaper.lopsided()),
            dc_block_target: weight(shaper.lopsided()),
            cached_out_db_bits: clamped_db.to_bits(),
            cached_out_gain: db_to_lin(f64::from(clamped_db)),
        }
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
        self.tone.set_target(f64::from(self.target.tone_hz));
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let drv = self.target;
        if ctx.carrying_on {
            self.current.mode = drv.mode;
        } else {
            self.current = drv;
        }

        if ctx.taking_over {
            self.dc_blocker.set_sample_rate(ctx.sample_rate);
            self.tone.set_target(f64::from(drv.tone_hz));
            if !ctx.carrying_on {
                self.tone.snap_to_target();
                let hz = self.tone.current();
                self.tone_lpf.set_cutoff(ctx.sample_rate, hz);
                self.cached_tone_key = (hz.to_bits(), ctx.sample_rate.to_bits());
            }
            return;
        }

        self.os = Halfband2x::new();
        self.dry_align = Halfband2xDryAlign::new();
        self.tone = LogSmoother::new_clamped(
            f64::from(drv.tone_hz),
            f64::from(DRIVE_MIN_TONE_HZ),
            f64::from(DRIVE_MAX_TONE_HZ),
        );
        let hz = self.tone.current();
        self.tone_lpf = TptOnePoleLpf::new(ctx.sample_rate, hz);
        self.cached_tone_key = (hz.to_bits(), ctx.sample_rate.to_bits());
        self.dc_blocker = DcBlocker::new(ctx.sample_rate);
        let shaper =
            DriveShaperCoeffs::new(f64::from(drv.drive), f64::from(drv.asymmetry), drv.mode);
        self.dc_block_target = weight(shaper.lopsided());
        self.dc_block = self.dc_block_target;
        self.tone_open = weight(open(drv.tone_hz));
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step(&mut self.current.drive, self.target.drive, s32);
        smooth_step(&mut self.current.asymmetry, self.target.asymmetry, s32);
        smooth_step(&mut self.current.output_db, self.target.output_db, s32);
        smooth_step(&mut self.current.mix, self.target.mix, s32);
        self.current.tone_hz = self.tone.step(s64) as f32;
        smooth_step(&mut self.dc_block, self.dc_block_target, s64);
        smooth_step(&mut self.tone_open, weight(open(self.target.tone_hz)), s64);
    }

    #[inline]
    fn control_tick(&mut self, sample_rate: f64) {
        let hz = self.tone.current();
        let key = (hz.to_bits(), sample_rate.to_bits());
        if key != self.cached_tone_key {
            self.cached_tone_key = key;
            self.tone_lpf.set_cutoff(sample_rate, hz);
        }
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let drv = self.current;
        let cv_mono = inputs.cv_mono();
        let eff_drive = sanitize_clamp(f64::from(drv.drive) + cv_mono, 0.0, 1.0, 0.0);
        let asym = sanitize_clamp(f64::from(drv.asymmetry), -1.0, 1.0, 0.0);
        let shaper_key = (eff_drive.to_bits(), asym.to_bits(), drv.mode);
        if shaper_key != self.cached_shaper_key {
            self.cached_shaper_key = shaper_key;
            self.cached_shaper = DriveShaperCoeffs::new(eff_drive, asym, drv.mode);
        }
        let dry_aligned = self.dry_align.process_stereo(inputs.in_audio);
        let shaped =
            shape_drive_oversampled_2x_coeffs(&mut self.os, inputs.in_audio, self.cached_shaper);
        // As in the insert: the blocker and the low-pass always run, and each is in the
        // path only as far as its weight says.
        self.dc_block_target = weight(self.cached_shaper.lopsided());
        let dc_free = self.dc_blocker.process_stereo(shaped);
        let level = mix_stereo(shaped, dc_free, self.dc_block);
        let filtered = self.tone_lpf.process_stereo(level);
        let toned = mix_stereo(filtered, level, self.tone_open);
        let clamped_db =
            sanitize_clamp(drv.output_db, DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB, 0.0);
        let out_db_bits = clamped_db.to_bits();
        if out_db_bits != self.cached_out_db_bits {
            self.cached_out_db_bits = out_db_bits;
            self.cached_out_gain = db_to_lin(f64::from(clamped_db));
        }
        let out_g = self.cached_out_gain;
        let wet = [toned[0] * out_g, toned[1] * out_g];
        mix_stereo(dry_aligned, wet, f64::from(drv.mix))
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.os.quiet()
            && self.dry_align.quiet()
            && self.tone_lpf.quiet()
            && self.dc_blocker.quiet()
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        adjust, build_zone, cable, dft_power, m, module, noise_through_a_drive, of, sounding, spec,
        start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use cadence_dsp::level::lin_to_db;
    use cadence_dsp::osc::Waveform;
    use cadence_dsp::saturate::DriveMode;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        DriveModule, InPort, ModuleKind, OutModule, PitchTracking, VcoModule,
    };

    #[test]
    fn asymmetry_gives_a_hard_clip_a_second_harmonic_and_leaves_no_dc() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // Drive module with HardClip + positive asymmetry (moderate drive so positive rail clips
        // asymmetrically against the unclipped negative half-cycle) generates strong 2nd harmonic & zero DC!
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
        let mut vd = sounding(&spec(&drv_zone, sr, 120.0), start(60, None));
        let mut sym_zone = drv_zone.clone();
        adjust(&mut sym_zone, 2, |kind| {
            if let ModuleKind::Drive(d) = kind {
                d.asymmetry = 0.0;
            }
        });

        let mut vsym = sounding(&spec(&sym_zone, sr, 120.0), start(60, None));
        let mut drv_buf = Vec::with_capacity(4800);
        let mut sym_buf = Vec::with_capacity(4800);
        let mut dc = 0.0;
        for i in 0..14_400 {
            let f = vd.next_frame(of(&bank));
            let sym = vsym.next_frame(of(&bank));
            if i >= 9600 {
                drv_buf.push(f64::from(f[0]));
                sym_buf.push(f64::from(sym[0]));
                dc += f64::from(f[0]);
            }
        }
        let h1 = dft_power(&drv_buf, 200.0, sr);
        let h2 = dft_power(&drv_buf, 400.0, sr);
        let h2_sym = dft_power(&sym_buf, 400.0, sr);
        assert!(
            h2 > h1 * 0.005 && h2 > h2_sym * 1000.0,
            "asymmetric HardClip must create strong 2nd harmonic vs symmetric: h1={h1}, h2={h2}, h2_sym={h2_sym}"
        );
        assert!(
            (dc / 4800.0).abs() < 2e-3,
            "a lopsided drive leaves no offset behind: {dc}"
        );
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
    fn a_take_over_at_another_rate_retunes_the_tone_filter() {
        let empty_bank = SampleBank::default();
        let z_sr = noise_through_a_drive();
        let g_sr = z_sr.graph().compiled();
        let mut v_sr = sounding(&spec(&z_sr, 48_000.0, 120.0), start(60, None));
        for _ in 0..64 {
            let _ = v_sr.next_frame(of(&empty_bank));
        }
        v_sr.stage(&spec(&z_sr, 96_000.0, 120.0))
            .take_over(start(62, None), true);
        // Run enough frames to pass control_tick; the DriveNode cached key must refresh for 96 kHz.
        let mut energy = 0.0_f64;
        for _ in 0..256 {
            let f = v_sr.next_frame(of(&empty_bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            energy += f64::from(f[0] * f[0]);
        }
        assert!(energy > 0.0);
        // Verify the DriveNode tone filter cache refreshed for 96 kHz.
        let drive_slot = g_sr.slot_for_module(m(2)).unwrap();
        if let ModuleNode::Drive(ref d) = v_sr.nodes[drive_slot] {
            assert_eq!(d.cached_tone_key.1, 96_000.0_f64.to_bits());
        } else {
            panic!("expected DriveNode at slot {drive_slot}");
        }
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
