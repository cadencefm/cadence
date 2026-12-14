//! 2x oversampled multi-mode waveshaper voice node with asymmetry, DC blocker, and tone LPF.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::{DcBlocker, TptOnePoleLpf};
use cadence_dsp::math::{
    db_to_lin_f64, mix_stereo_f64, sanitize_clamp_f32, sanitize_clamp_f64, smooth_step_f32,
    LogSmoother,
};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::saturate::{
    shape_drive_oversampled_2x_coeffs, DriveMode, DriveShaperCoeffs, Halfband2x,
    Halfband2xDryAlign, DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB,
    DRIVE_MIN_TONE_HZ,
};
use cadence_sound::instrument::DriveModule;

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct DriveNode {
    current: DriveModule,
    target: DriveModule,
    os: Halfband2x,
    dry_align: Halfband2xDryAlign,
    tone_lpf: TptOnePoleLpf,
    dc_blocker: DcBlocker,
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
        let init_drive = sanitize_clamp_f64(f64::from(params.drive), 0.0, 1.0, 0.0);
        let init_asym = sanitize_clamp_f64(f64::from(params.asymmetry), -1.0, 1.0, 0.0);
        let clamped_db = sanitize_clamp_f32(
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
            cached_shaper: DriveShaperCoeffs::new(init_drive, init_asym, params.mode),
            cached_out_db_bits: clamped_db.to_bits(),
            cached_out_gain: db_to_lin_f64(f64::from(clamped_db)),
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
        if ctx.eff_legato {
            self.current.mode = drv.mode;
        } else {
            self.current = drv;
        }

        if ctx.eff_retarget {
            self.dc_blocker.set_sample_rate(ctx.sample_rate);
            self.tone.set_target(f64::from(drv.tone_hz));
            if !ctx.eff_legato {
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
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f32(&mut self.current.drive, self.target.drive, s32);
        smooth_step_f32(&mut self.current.asymmetry, self.target.asymmetry, s32);
        smooth_step_f32(&mut self.current.output_db, self.target.output_db, s32);
        smooth_step_f32(&mut self.current.mix, self.target.mix, s32);
        self.current.tone_hz = self.tone.step(s64) as f32;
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
        let eff_drive = sanitize_clamp_f64(f64::from(drv.drive) + cv_mono, 0.0, 1.0, 0.0);
        let asym = sanitize_clamp_f64(f64::from(drv.asymmetry), -1.0, 1.0, 0.0);
        let shaper_key = (eff_drive.to_bits(), asym.to_bits(), drv.mode);
        if shaper_key != self.cached_shaper_key {
            self.cached_shaper_key = shaper_key;
            self.cached_shaper = DriveShaperCoeffs::new(eff_drive, asym, drv.mode);
        }
        let dry_aligned = self.dry_align.process_stereo(inputs.in_audio);
        let shaped =
            shape_drive_oversampled_2x_coeffs(&mut self.os, inputs.in_audio, self.cached_shaper);
        let dc_free = self.dc_blocker.process_stereo(shaped);
        let toned = self.tone_lpf.process_stereo(dc_free);
        let clamped_db =
            sanitize_clamp_f32(drv.output_db, DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB, 0.0);
        let out_db_bits = clamped_db.to_bits();
        if out_db_bits != self.cached_out_db_bits {
            self.cached_out_db_bits = out_db_bits;
            self.cached_out_gain = db_to_lin_f64(f64::from(clamped_db));
        }
        let out_g = self.cached_out_gain;
        let wet = [toned[0] * out_g, toned[1] * out_g];
        mix_stereo_f64(dry_aligned, wet, f64::from(drv.mix))
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.os.quiet()
            && self.dry_align.quiet()
            && self.tone_lpf.quiet()
            && self.dc_blocker.quiet()
    }
}
