//! Multi-mode ZDF filter voice node (SVF 12 dB, Acid ladder 18/24 dB, and TPT 6 dB LPF).

use super::{
    filter_key_track_octaves, process_single_frame_via_block, smooth_f32_settled, BlockInputs,
    BlockProcessCtx, NodeInputs, ProcessCtx, SubrateCvTracker, TriggerCtx, TriggerState,
    VoiceLocks, VoiceModule,
};
use cadence_core::dsp::{
    clamp_freq_hz, filter_velocity_mod, flush_denormal_f64, mix_stereo_f64, octaves_to_ratio_f64,
    sanitize_clamp_f32, sanitize_clamp_f64, stereo_mid_f64, AcidCoeffs, AcidLadder, LogSmoother,
    ModalResonator, SoftClipCoeffs, Svf, SvfCoeffs, TptOnePoleLpf, AUDIBLE_MIN_HZ,
};
use cadence_core::rack::{FilterMode, FilterModule, ModuleKind, ModuleParam};

const FILTER_CV_RATE_HZ: f64 = 12_000.0;
const BIG_CV_JUMP_OCTAVES: f64 = 0.25;
const FILTER_MIN_CUTOFF_HZ: f64 = AUDIBLE_MIN_HZ as f64;
const FILTER_FALLBACK_CUTOFF_HZ: f64 = 1_000.0;
const FILTER_MAX_MOD_OCTAVES: f64 = 12.0;

#[inline]
fn run_filter_mode_block(
    in_audio: &[[f64; 2]],
    out: &mut [[f64; 2]],
    use_drive: bool,
    drive_coeffs: SoftClipCoeffs,
    mix: f64,
    mut step_wet: impl FnMut([f64; 2]) -> [f64; 2],
) {
    for (x, dst) in in_audio.iter().zip(out.iter_mut()) {
        let driven = if use_drive {
            [drive_coeffs.shape(x[0]), drive_coeffs.shape(x[1])]
        } else {
            *x
        };
        let wet = step_wet(driven);
        let y = mix_stereo_f64(*x, wet, mix);
        *dst = [flush_denormal_f64(y[0]), flush_denormal_f64(y[1])];
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct FilterNode {
    current: FilterModule,
    pub target: FilterModule,
    svf: Svf,
    acid: AcidLadder,
    one_pole: TptOnePoleLpf,
    svf_coeffs: SvfCoeffs,
    acid_coeffs: AcidCoeffs,
    cutoff: LogSmoother,
    pub effective_cutoff_hz: f32,
    cv_tracker: SubrateCvTracker,
    has_cv: bool,
    cached_drive_bits: u64,
    cached_drive_coeffs: SoftClipCoeffs,
    cached_coeff_key: (FilterMode, u64, u32, u64),
}

impl FilterNode {
    #[inline]
    pub(super) fn new(params: FilterModule, sample_rate: f64) -> Self {
        let fc = clamp_freq_hz(
            f64::from(params.cutoff_hz),
            FILTER_MIN_CUTOFF_HZ,
            sample_rate,
            FILTER_FALLBACK_CUTOFF_HZ,
        );
        let drv = f64::from(sanitize_clamp_f32(params.drive, 0.0, 1.0, 0.0));
        Self {
            current: params,
            target: params,
            svf: Svf::default(),
            acid: AcidLadder::default(),
            one_pole: TptOnePoleLpf::new(sample_rate, fc),
            svf_coeffs: SvfCoeffs::new(sample_rate, fc, params.resonance),
            acid_coeffs: AcidCoeffs::new(sample_rate, fc, params.resonance),
            cutoff: LogSmoother::new(f64::from(params.cutoff_hz), FILTER_MIN_CUTOFF_HZ),
            effective_cutoff_hz: fc as f32,
            cv_tracker: SubrateCvTracker::new(sample_rate, FILTER_CV_RATE_HZ),
            has_cv: false,
            cached_drive_bits: drv.to_bits(),
            cached_drive_coeffs: SoftClipCoeffs::new(drv),
            cached_coeff_key: (
                params.mode,
                fc.to_bits(),
                params.resonance.to_bits(),
                sample_rate.to_bits(),
            ),
        }
    }

    #[cfg(test)]
    pub(in crate::modular_voice) fn cv_subrate_mask(&self) -> u32 {
        self.cv_tracker.mask()
    }

    #[inline]
    fn update_coeffs(
        &mut self,
        sample_rate: f64,
        mode: FilterMode,
        cutoff_hz: f64,
        resonance: f32,
    ) {
        let key = (
            mode,
            cutoff_hz.to_bits(),
            resonance.to_bits(),
            sample_rate.to_bits(),
        );
        if key == self.cached_coeff_key {
            return;
        }
        self.cached_coeff_key = key;
        match mode {
            FilterMode::AcidLowPass => {
                self.acid_coeffs = AcidCoeffs::new(sample_rate, cutoff_hz, resonance);
            }
            FilterMode::LowPass6 => {
                self.one_pole.set_cutoff(sample_rate, cutoff_hz);
            }
            _ => {
                self.svf_coeffs = SvfCoeffs::new(sample_rate, cutoff_hz, resonance);
            }
        }
    }

    #[inline]
    fn apply_modulated_coeffs(
        &mut self,
        sr: f64,
        flt: FilterModule,
        note_pitch: f64,
        velocity: f64,
        cv_octaves: f64,
        filter_env_level: f64,
    ) {
        let key_oct = filter_key_track_octaves(note_pitch, flt.key_tracking);
        let vel_mod = filter_velocity_mod(
            flt.mode,
            velocity,
            filter_env_level,
            flt.vel_amount,
            flt.resonance,
        );
        let total_oct = sanitize_clamp_f64(
            key_oct + cv_octaves + vel_mod.cutoff_octaves,
            -FILTER_MAX_MOD_OCTAVES,
            FILTER_MAX_MOD_OCTAVES,
            0.0,
        );
        let fc = clamp_freq_hz(
            self.cutoff.current() * octaves_to_ratio_f64(total_oct),
            FILTER_MIN_CUTOFF_HZ,
            sr,
            FILTER_FALLBACK_CUTOFF_HZ,
        );
        self.effective_cutoff_hz = fc as f32;
        self.update_coeffs(sr, flt.mode, fc, vel_mod.resonance);
    }
}

impl VoiceModule for FilterNode {
    impl_voice_module_targets!(Filter);

    #[inline]
    fn sync_target_logs(&mut self) {
        self.cutoff.set_target(f64::from(self.target.cutoff_hz));
    }

    #[inline]
    fn update_continuous(&mut self, src: &ModuleKind, module_id: u16, locks: VoiceLocks<'_>) {
        let ModuleKind::Filter(s) = src else {
            return;
        };
        if !locks.is_module_locked(module_id, ModuleParam::Cutoff) {
            self.target.cutoff_hz = s.cutoff_hz;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Resonance) {
            self.target.resonance = s.resonance;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Drive) {
            self.target.drive = s.drive;
        }
        if !locks.is_module_locked(module_id, ModuleParam::KeyTrack) {
            self.target.key_tracking = s.key_tracking;
        }
        if !locks.is_module_locked(module_id, ModuleParam::VelAmount) {
            self.target.vel_amount = s.vel_amount;
        }
        if !locks.is_module_locked(module_id, ModuleParam::Mix) {
            self.target.mix = s.mix;
        }
        self.sync_target_logs();
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let prev_mode = self.current.mode;
        let flt = self.target;
        if ctx.eff_legato {
            self.current.mode = flt.mode;
        } else {
            self.current = flt;
        }

        let sr = ctx.sample_rate;
        self.cv_tracker.reconfigure(sr, FILTER_CV_RATE_HZ, false);
        if ctx.eff_retarget {
            if prev_mode != flt.mode {
                self.svf.reset();
                self.acid.reset();
                self.one_pole.reset();
                self.cv_tracker.reset_cv();
            }
            self.has_cv = ctx.has_cv;
            self.cutoff.set_target(f64::from(flt.cutoff_hz));
            if !ctx.eff_legato {
                self.cutoff.snap_to_target();
            }
            let fc = clamp_freq_hz(
                self.cutoff.current(),
                FILTER_MIN_CUTOFF_HZ,
                sr,
                FILTER_FALLBACK_CUTOFF_HZ,
            );
            self.effective_cutoff_hz = fc as f32;
            self.update_coeffs(sr, self.current.mode, fc, self.current.resonance);
            return;
        }

        let fc = clamp_freq_hz(
            f64::from(flt.cutoff_hz),
            FILTER_MIN_CUTOFF_HZ,
            sr,
            FILTER_FALLBACK_CUTOFF_HZ,
        );
        self.svf = Svf::default();
        self.acid = AcidLadder::default();
        self.one_pole = TptOnePoleLpf::new(sr, fc);
        self.svf_coeffs = SvfCoeffs::new(sr, fc, flt.resonance);
        self.acid_coeffs = AcidCoeffs::new(sr, fc, flt.resonance);
        self.cached_coeff_key = (
            flt.mode,
            fc.to_bits(),
            flt.resonance.to_bits(),
            sr.to_bits(),
        );
        self.cutoff = LogSmoother::new(f64::from(flt.cutoff_hz), FILTER_MIN_CUTOFF_HZ);
        self.effective_cutoff_hz = fc as f32;
        self.cv_tracker.reset_cv();
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) -> bool {
        let s32 = s64 as f32;
        self.current.cutoff_hz = self.cutoff.step(s64) as f32;
        let mut settled = self.cutoff.is_settled();
        settled &= smooth_f32_settled(&mut self.current.resonance, self.target.resonance, s32);
        settled &= smooth_f32_settled(&mut self.current.drive, self.target.drive, s32);
        settled &= smooth_f32_settled(
            &mut self.current.key_tracking,
            self.target.key_tracking,
            s32,
        );
        settled &= smooth_f32_settled(&mut self.current.vel_amount, self.target.vel_amount, s32);
        settled &= smooth_f32_settled(&mut self.current.mix, self.target.mix, s32);
        settled
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        process_single_frame_via_block(self, inputs, ctx)
    }

    #[inline]
    fn process_block(
        &mut self,
        inputs: &BlockInputs<'_>,
        ctx: &mut BlockProcessCtx<'_>,
        out: &mut [[f64; 2]],
    ) {
        let flt = self.current;
        let sr = ctx.sample_rate;
        let drv = f64::from(sanitize_clamp_f32(flt.drive, 0.0, 1.0, 0.0));
        let use_drive = drv > 0.0;
        let drive_coeffs = if use_drive {
            let drv_bits = drv.to_bits();
            if drv_bits != self.cached_drive_bits {
                self.cached_drive_bits = drv_bits;
                self.cached_drive_coeffs = SoftClipCoeffs::new(drv);
            }
            self.cached_drive_coeffs
        } else {
            self.cached_drive_coeffs
        };
        let mix = f64::from(flt.mix);
        let in_audio = inputs.in_audio;

        if !self.has_cv {
            if self
                .cv_tracker
                .advance_no_cv_block(ctx.start_ctrl, ctx.ctrl_mask, out.len())
            {
                self.apply_modulated_coeffs(sr, flt, ctx.note_pitch, ctx.velocity, 0.0, 0.0);
            }
            match flt.mode {
                FilterMode::AcidLowPass => {
                    let coeffs = self.acid_coeffs;
                    run_filter_mode_block(in_audio, out, use_drive, drive_coeffs, mix, |driven| {
                        self.acid.process_stereo(driven, coeffs)
                    });
                }
                FilterMode::LowPass6 => {
                    run_filter_mode_block(in_audio, out, use_drive, drive_coeffs, mix, |driven| {
                        self.one_pole.process_stereo(driven)
                    });
                }
                mode => {
                    let coeffs = self.svf_coeffs;
                    run_filter_mode_block(in_audio, out, use_drive, drive_coeffs, mix, |driven| {
                        self.svf.process_stereo(driven, coeffs, mode)
                    });
                }
            }
            return;
        }

        for (i, dst) in out.iter_mut().enumerate() {
            let x = in_audio[i];
            let cv_octaves = stereo_mid_f64(inputs.cv_stereo[i]);
            if self.cv_tracker.poll(
                cv_octaves,
                ctx.control_tick_at(i),
                true,
                BIG_CV_JUMP_OCTAVES,
                false,
            ) {
                self.apply_modulated_coeffs(
                    sr,
                    flt,
                    ctx.note_pitch,
                    ctx.velocity,
                    cv_octaves,
                    inputs.filter_env_level[i],
                );
            }
            let driven = if use_drive {
                [drive_coeffs.shape(x[0]), drive_coeffs.shape(x[1])]
            } else {
                x
            };
            let wet = match flt.mode {
                FilterMode::AcidLowPass => self.acid.process_stereo(driven, self.acid_coeffs),
                FilterMode::LowPass6 => self.one_pole.process_stereo(driven),
                mode => self.svf.process_stereo(driven, self.svf_coeffs, mode),
            };
            let y = mix_stereo_f64(x, wet, mix);
            *dst = [flush_denormal_f64(y[0]), flush_denormal_f64(y[1])];
        }
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.svf.quiet() && self.acid.quiet() && self.one_pole.quiet()
    }
}
