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
        if !ctx.eff_legato {
            self.current = self.target;
        }
        if ctx.eff_retarget {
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
