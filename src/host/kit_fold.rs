//! Folding a source channel's gain, pan and reference velocity into a zone, so that the
//! zone played live matches the kit baked from it.

/// Fold source-project channel/master/velocity gain and pan into this live synth zone so
/// playback matches a baked `[Sampler -> Out(pan = 0)]` WAV kit 1:1.
///
/// Reference bake velocity is folded into `Out.gain_db` so playback at velocity `1.0`
/// drives `OutNode`'s soft safety guard identically to the baked WAV render; the remaining
/// post-`Out` gain (including center-pan parity from `cadence_dsp::gain::pan_mono_equal_power(0.0)`)
/// is returned in dB for the caller to lift onto `RackPatch.gain_db` + relative `zone.gain_db`.
pub fn fold_channel_mix(
    &mut self,
    inst_rack: &RackPatch,
    channel_gain: f32,
    channel_pan: f32,
    master_gain: f32,
    ref_velocity: f32,
) -> f32 {
    let ref_vel_db = cadence_dsp::math::lin_to_db(ref_velocity.max(1e-6));
    let out_gain = ModuleParam::GainDb.spec().span();
    let mut rem_ref_db = ref_vel_db;
    for module in &mut self.modules {
        if let ModuleKind::Out(out) = &mut module.kind {
            let target = out.gain_db + ref_vel_db;
            let clamped = out_gain.clamp(target);
            out.gain_db = clamped;
            rem_ref_db = target - clamped;
        }
    }
    let center_pan_gain = cadence_dsp::gain::pan_mono_equal_power(0.0)[0];
    let post_db = self.gain_db
        + inst_rack.gain_db
        + rem_ref_db
        + cadence_dsp::math::lin_to_db(
            (channel_gain * master_gain * center_pan_gain).max(1e-6),
        );
    self.gain_db = 0.0;
    self.pan = ZoneParam::Pan
        .spec()
        .span()
        .clamp(self.pan + inst_rack.pan + channel_pan);
    post_db
}
