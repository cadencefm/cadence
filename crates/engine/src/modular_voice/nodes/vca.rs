//! Voltage-controlled amplifier and 4-quadrant audio-rate ring modulator voice node.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::smooth::{Pace, Smooth};
use cadence_sound::instrument::{ModuleParam, VcaModule};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct VcaNode {
    gain: Smooth<f32>,
    bias: Smooth<f32>,
    target: VcaModule,
    has_cv: bool,
}

impl VcaNode {
    #[inline]
    pub(super) fn new(params: VcaModule) -> Self {
        Self {
            gain: Smooth::new(params.gain),
            bias: Smooth::new(params.bias),
            target: params,
            has_cv: false,
        }
    }

    /// Whether the amplifier's bias has settled at exact zero, so with no control signal
    /// it passes exact silence.
    #[inline]
    pub(in crate::modular_voice) fn bias_is_zero(&self) -> bool {
        self.bias.is_settled() && self.bias.current() == 0.0
    }

    /// Whether the amplifier's bias is aimed at zero.
    #[inline]
    pub(in crate::modular_voice) fn target_bias_is_zero(&self) -> bool {
        self.target.bias == 0.0
    }
}

impl VoiceModule for VcaNode {
    type Settings = VcaModule;

    #[inline]
    fn target(&mut self) -> &mut VcaModule {
        &mut self.target
    }

    #[inline]
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        match param {
            ModuleParam::VcaGain => self.gain.aim(self.target.gain, pace),
            ModuleParam::VcaBias => self.bias.aim(self.target.bias, pace),
            _ => {}
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        if !ctx.taking_over {
            self.gain.snap(self.target.gain);
            self.bias.snap(self.target.bias);
        } else {
            self.sync_targets(Pace::Glide);
        }
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        self.gain.step(s32);
        self.bias.step(s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, _ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let gain = f64::from(self.gain.current());
        if self.has_cv {
            let bias = f64::from(self.bias.current());
            [
                inputs.in_audio[0] * gain * (bias + inputs.cv_stereo[0]),
                inputs.in_audio[1] * gain * (bias + inputs.cv_stereo[1]),
            ]
        } else {
            [inputs.in_audio[0] * gain, inputs.in_audio[1] * gain]
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        build_zone, cable, dft_power, module, of, sounding, spec, start,
    };
    use cadence_dsp::osc::Waveform;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        InPort, ModuleKind, OutModule, PitchTracking, VcaModule, VcoModule,
    };

    #[test]
    fn a_vca_with_no_bias_multiplies_its_input_by_its_cv() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // 4-quadrant Ring Modulator via VCA (`bias = 0.0`, `VCO1 (500 Hz) -> VCA.In`, `VCO2 (150 Hz) -> VCA.Cv`).
        let rm_zone = build_zone(
            vec![
                module(
                    1,
                    "Carrier",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 500.0,
                        level: 1.0,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "Mod",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 150.0,
                        level: 1.0,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    3,
                    "RingVCA",
                    ModuleKind::Vca(VcaModule {
                        gain: 1.0,
                        bias: 0.0,
                    }),
                ),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 3, InPort::In, 1.0),
                cable(2, 2, 3, InPort::Cv, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
            ],
        );
        let mut v_rm = sounding(sr, &spec(&rm_zone, 120.0), start(60, None));
        let mut rm_samples = Vec::with_capacity(9600);
        for i in 0..14_400 {
            let f = v_rm.next_frame(of(&bank));
            if i >= 4800 {
                rm_samples.push(f64::from(f[0]));
            }
        }
        let carrier = dft_power(&rm_samples, 500.0, sr);
        let diff = dft_power(&rm_samples, 350.0, sr);
        let sum = dft_power(&rm_samples, 650.0, sr);
        assert!(
            diff > 1e-3 && sum > 1e-3,
            "Ring mod must create 350 Hz ({diff}) and 650 Hz ({sum}) sidebands"
        );
        assert!(
            carrier < diff * 1e-4,
            "4-quadrant ring mod must suppress carrier 500 Hz ({carrier}) vs sideband ({diff})"
        );
    }
}
