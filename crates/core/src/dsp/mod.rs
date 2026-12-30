//! Pure, composable, zero-allocation, zero-I/O DSP library for Cadence.
//!
//! Serves as the single mathematical source of truth shared by both real-time
//! audio synthesis/mixing (`cadence-engine`) and GPU visualizer curves
//! (`cadence-app::view`), making DSP-vs-UI drift and intra-engine duplication
//! structurally impossible.

pub(crate) mod biquad;
pub(crate) mod chorus;
pub(crate) mod delay;
pub(crate) mod dither;
pub(crate) mod dynamics;
pub(crate) mod env;
pub(crate) mod filter;
pub(crate) mod gain;
pub(crate) mod lofi;
pub(crate) mod math;
mod meter;
pub(crate) mod noise;
pub(crate) mod osc;
mod rack_filter;
pub(crate) mod resample;
pub(crate) mod resonator;
pub(crate) mod reverb;
mod sample_reader;
pub(crate) mod sampler_voice;
pub(crate) mod saturate;
pub(crate) mod slice;
pub(crate) mod tone;

#[cfg(test)]
mod contract_tests;

pub use biquad::{
    eq_band_half_gain_edges, eq_response_db, BiquadCoeffs, DcBlock, DcBlocker, Eq, StereoBiquad,
    TptOnePoleHpf, TptOnePoleLpf, EQ_HIGH_SHELF_HZ, EQ_HPF_BYPASS_HZ, EQ_LOW_SHELF_HZ,
    RBJ_MAX_GAIN_DB,
};
pub use chorus::{eval_quadrature, Chorus, QuadratureLfo};
pub use delay::{Delay, DelayLine, MonoDelayLine};
pub use dither::Dither;
pub use dynamics::{
    limiter_lookahead_frames, soft_knee_gr_db, soft_knee_gr_db_f64, Compressor, Limiter,
    COMPRESSOR_KNEE_DB, LIMITER_KNEE_DB, LIMITER_LOOKAHEAD_SEC,
};
pub use env::{
    eval_adsr_curve, eval_modular_env_curve, AdsrStage, AdsrState, EnvMode, HoldDecayEnv,
    ModularEnv, ModularEnvParams, RhythmicEnv,
};
pub use filter::{
    acid_accent_amount, acid_filter_decay_ms, acid_ladder_transfer, filter_magnitude,
    filter_magnitude_db, filter_mix_magnitude_db, filter_transfer, filter_velocity_mod,
    one_pole_lpf_transfer, svf_transfer, AcidAccentMod, AcidCoeffs, AcidLadder, FilterCircuit,
    RhythmicFilter, Svf, SvfCoeffs, ACID_ACCENT_THRESHOLD, ACID_FILTER_VEL_MAX,
};
pub use gain::{
    apply_fader_gain, apply_pan_balance, apply_stereo_spread, apply_strip_gain,
    channel_gain_to_norm, duck_recovery_gain, format_db_fixed, format_db_value, format_gain_db,
    norm_to_channel_gain, nudge_channel_gain_db, pan_mono_equal_power, pan_mono_equal_power_f64,
    pan_stereo_balance, pan_stereo_balance_f64, stereo_mid_f32, stereo_mid_f64,
    stereo_ms_decode_f64, stereo_ms_encode_f64, stereo_ms_width_uncorrelated,
    stereo_ms_width_uncorrelated_f64, StereoMeterBallistics, CHANNEL_GAIN_UNITY_NORM,
    MAX_CHANNEL_GAIN, MAX_CHANNEL_GAIN_CEILING_DB, MAX_CHANNEL_GAIN_DB,
};
pub use lofi::{
    lofi_quantize, lofi_quantize_f64, lofi_transfer_sample, LoFiProcessor, LOFI_BYPASS_BITS,
    LOFI_MAX_BITS, LOFI_MAX_RATE_HZ, LOFI_MIN_BITS, LOFI_MIN_RATE_HZ,
};
pub use math::{
    apply_stereo_edge_fades, apply_stereo_fade_out, clamp_freq_hz, control_stride_last_tick,
    control_stride_mask, db_to_lin, db_to_lin_f64, db_to_meter_norm, decay_coeff_60db_ms,
    decay_factor_secs, flush_denormal_f32, flush_denormal_f64, glide_coeff_ms, hann_fade_in,
    hann_fade_out, hermite4_f32, hermite4_f64, lerp_f32, lerp_stereo_f32, lin_to_db, lin_to_db_f64,
    lin_to_meter_norm, linear_fade_out_gain, log_to_norm, midi_to_hz, mix_stereo_f32,
    mix_stereo_f64, norm_to_log, octaves_to_ratio_f32, octaves_to_ratio_f64, one_pole_alpha_secs,
    one_pole_coeff_ms, one_pole_decay_ms, pcm_i16_level, peak_follower_step, quantize_pcm_i16,
    quantize_pcm_i24, sanitize_bpm, sanitize_clamp_f32, sanitize_clamp_f64, sanitize_frame,
    sanitize_sample, sanitize_sample_f64, sanitize_sample_rate, semitones_to_ratio_f32,
    semitones_to_ratio_f64, smooth_step_f32, smooth_step_f64, smoothstep_f32, step_seconds_at_bpm,
    BypassFader, BypassStep, LogSmoother, PeakHold, Smoother, AUDIO_SUB_BLOCK_FRAMES,
    BYPASS_FADE_MS, BYPASS_SETTLE_EPS, CHOKE_MS, DB_CEILING_F32, DB_CEILING_F64, DECAY_LN_60DB,
    DEFAULT_TEMPO_BPM, FAST_RELEASE_MS, LN_100, MAX_TEMPO_BPM, METER_GRATICULE_DB,
    METER_GRATICULE_NORMS, METER_MAX_DB, METER_MIN_DB, METER_SCALE_MARKS, METER_ZERO_DB_NORM,
    MIN_TEMPO_BPM, NYQUIST_SAFE_RATIO, PCM_24_MAX, SMOOTH_SETTLE_EPS_F32, SMOOTH_SETTLE_EPS_F64,
    STEP_BPM_SECONDS, TAIL_SILENCE_FLOOR_F32, TAIL_SILENCE_FLOOR_F64,
};
pub use meter::{stereo_peak_db, stereo_rms_db, StereoSignalMeter};
pub use noise::{
    mix_seed, pink_tilt_db, NoiseGen, PinkFilter, XorShift32, GOLDEN_RATIO_32, NOISE_HPF_BYPASS_HZ,
    NOISE_LPF_BYPASS_HZ, NOISE_REF_SAMPLE_RATE, PINK_TILT_DB_PER_OCTAVE, PINK_TILT_REF_HZ,
    SECONDARY_WEYL_SALT_32,
};
pub use osc::{
    fm_depth_from_amount, ideal_waveform, ideal_waveform_f64, oscillator_sample, phase_wrap,
    poly_blamp, poly_blep, step_vco_bank, step_vco_bank_fm_2x, unison_detune_ratio,
    unison_gain_comp, unison_offsets, PhaseClock, UnisonVoiceOffset, VcoStepParams, MAX_UNISON,
};
pub use rack_filter::RackLowPass;
pub use resample::resample_stereo;
pub use resonator::{
    resonator_mode_descriptors, ModalResonator, ResonatorModeDescriptor, RESONATOR_AUDIBLE_MAX_HZ,
    RESONATOR_MAX_DECAY_MS, RESONATOR_MAX_HZ, RESONATOR_MIN_DECAY_MS, RESONATOR_MIN_HZ,
    RESONATOR_MODES, RESONATOR_REF_SAMPLE_RATE,
};
pub use reverb::{reverb_hf_rt60_envelope, reverb_rt60_envelope, Reverb};
pub use sample_reader::SampleReader;
pub use sampler_voice::{SamplerCursor, SamplerRegion};
pub use saturate::{
    asymmetric_drive_shape, asymmetric_drive_shape_f64, drive_shape_mode, drive_shape_mode_asym,
    drive_shape_mode_asym_f64, drive_shape_mode_f64, drive_transfer_sample, feedback_guard_f64,
    soft_clip_drive, soft_clip_drive_f64, soft_knee_guard_f64, Drive, DriveShaperCoeffs,
    Halfband2x, SoftClipCoeffs, VoiceDrive, DRIVE_MAX_OUTPUT_DB, DRIVE_MIN_OUTPUT_DB,
    FEEDBACK_GUARD_CEILING, FEEDBACK_GUARD_HEADROOM, FEEDBACK_GUARD_KNEE,
};
pub use slice::{
    compute_waveform_peaks_and_rms_window, compute_waveform_peaks_window, default_zero_snap_radius,
    detect_grid_slices, detect_transient_slices, extract_trimmed_voice_buffers,
    fade_sample_buffers, normalize_sample_buffers, reverse_sample_buffers, slice_markers,
    slice_regions, snap_to_zero_crossing, trim_sample_buffers, LivePeakRecorder, SliceMarker,
    TrimmedVoiceBuffers, DEFAULT_NORMALIZE_TARGET_DBFS, MAX_NORMALIZE_TARGET_DBFS,
    MAX_TRANSIENT_GAP_MS, MIN_NORMALIZE_TARGET_DBFS, MIN_TRANSIENT_GAP_MS,
};
pub use tone::{tone_response_db, TONE_MAX_HZ, TONE_MIN_HZ};

/// Uniform zero-allocation stereo insert effect contract implemented by all
/// native Cadence studio effects (`Eq`, `RhythmicFilter`, `Compressor`,
/// `Limiter`, `Drive`, `Chorus`, `Delay`, `Reverb`).
pub trait StereoEffect {
    /// Process one stereo sample frame; when `bypassed` is true, pass dry audio
    /// with click-free crossfade and consistent delay/tail handling.
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2];

    /// Fast block-level check for idle-bypassed state (typically delegates to
    /// [`BypassFader::check_idle_bypass`]).
    ///
    /// When `true`, [`StereoEffect::process_block`] sanitizes the buffer in place and
    /// advances silent state in O(1) without executing per-frame audio DSP.
    /// Fixed-latency effects (`Limiter`) keep the default `false` so PDC delay stays aligned.
    #[inline]
    fn check_idle_bypass(&mut self, _bypassed: bool) -> bool {
        false
    }

    /// Process a contiguous stereo sub-block in place with bit-exact parity to
    /// frame-by-frame [`StereoEffect::process`].
    #[inline]
    fn process_block(&mut self, buf: &mut [[f32; 2]], bypassed: bool) {
        if buf.is_empty() {
            return;
        }
        if self.check_idle_bypass(bypassed) {
            for frame in buf.iter_mut() {
                *frame = sanitize_frame(*frame);
            }
            self.advance_silent_frames(buf.len(), true);
            return;
        }
        for frame in buf.iter_mut() {
            *frame = self.process(*frame, bypassed);
        }
    }

    /// Process a contiguous stereo sub-block in place, additionally writing per-frame
    /// instantaneous gain reduction in dB into `gr_out` for dynamics processors.
    ///
    /// Returns `true` if this effect produces dynamics gain-reduction telemetry
    /// (`Compressor`, `Limiter`), or `false` otherwise.
    #[inline]
    fn process_block_with_gr(
        &mut self,
        buf: &mut [[f32; 2]],
        bypassed: bool,
        _gr_out: &mut [f32],
    ) -> bool {
        self.process_block(buf, bypassed);
        false
    }

    /// Clear internal filter/delay/envelope state without heap allocation.
    fn reset(&mut self);

    /// Fixed processing latency in sample frames reported for parallel PDC.
    fn latency_frames(&self) -> usize {
        0
    }

    /// Instantaneous dynamics gain reduction in dB (`>= 0.0`) for dynamics processors.
    fn gain_reduction_db(&self) -> Option<f32> {
        None
    }

    /// True when internal delay/reverb/filter/envelope/lookahead state is completely
    /// drained and bypass crossfade is settled for `bypassed`, so feeding `[0.0, 0.0]`
    /// produces `[0.0, 0.0]` with no ringing tail or state drift.
    fn is_quiet(&self, bypassed: bool) -> bool;

    /// Advance parameter smoothers, control-rate coefficient caches, and free-running
    /// clocks/LFOs across `frames` silent or idle-bypassed samples without running the
    /// audio processing path.
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool);
}
