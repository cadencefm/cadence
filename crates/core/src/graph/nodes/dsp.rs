//! Modular synthesis sources (`Vco`, `Sampler`, `Noise`, `AudioIn`), modulators (`Env`, `Lfo`),
//! and voice/stream synthesis processors (`Filter`, `Drive`, `LoFi`, `Resonator`, `Vca`).

use super::{db, hz, impl_dsp_node_spec, lin, param_table, semi, NodeSpec, BIP_PCT, PCT};
use crate::dsp::env::EnvMode;
use crate::dsp::gain::{CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN};
use crate::dsp::lofi::{LOFI_MAX_BITS, LOFI_MAX_RATE_HZ, LOFI_MIN_BITS, LOFI_MIN_RATE_HZ};
use crate::dsp::resonator::{
    RESONATOR_MAX_DECAY_MS, RESONATOR_MAX_HZ, RESONATOR_MIN_DECAY_MS, RESONATOR_MIN_HZ,
};
use crate::dsp::saturate::{
    DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB, DRIVE_MIN_TONE_HZ,
};
use crate::graph::params::{ParamSpec, ValueScale};
use crate::mixer::DriveMode;
use crate::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, LoFiModule, ModuleKind,
    NoiseColor, NoiseModule, PitchTracking, ResonatorMode, ResonatorModule, SamplerModule,
    TriggerMode, VcaModule, VcoModule, Waveform, LFO_DIVISIONS, LFO_DIVISION_LABELS,
};
use crate::runtime::AudioInputMode;
use crate::sampler::SampleLoopMode;
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};

const SAMPLER_FRAME_HORIZON: f32 = 1_000_000.0;

const fn log_scale(min: f32, max: f32, unit: &'static str) -> ValueScale {
    ValueScale::Log { min, max, unit }
}

fn default_one() -> f32 {
    1.0
}

/// Hardware audio input stream node specification.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioInSpec {
    #[serde(default)]
    pub mode: AudioInputMode,
    #[serde(default = "default_one")]
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
}

impl Default for AudioInSpec {
    fn default() -> Self {
        Self {
            mode: AudioInputMode::Stereo,
            gain: 1.0,
            pan: 0.0,
        }
    }
}

param_table!(
    VCO_SPECS = [
        (
            0,
            W,
            "Waveform",
            ValueScale::Choice(&["Sine", "Triangle", "Saw", "Pulse"]),
            2.0 / 3.0,
            OnTrigger
        ),
        (1, T, "Tune", semi(-48, 48), 0.5, Continuous),
        (2, F, "Fine", lin(-100.0, 100.0, 1.0, "ct"), 0.5, Continuous),
        (
            3,
            P,
            "Pulse Width",
            lin(0.05, 0.95, 0.01, ""),
            0.5,
            Continuous
        ),
        (4, A, "Phase", lin(0.0, 360.0, 5.0, "deg"), 0.0, OnTrigger),
        (5, V, "Level", PCT, 0.75, Continuous),
        (
            6,
            M,
            "Pitch Track",
            ValueScale::Choice(&["Chromatic", "Fixed"]),
            0.0,
            OnTrigger
        ),
        (
            7,
            X,
            "Fixed Freq",
            hz(20.0, 20_000.0),
            0.447_474_2,
            Continuous
        ),
        (8, U, "Unison", lin(1.0, 7.0, 1.0, ""), 0.0, OnTrigger),
        (
            9,
            D,
            "Detune",
            lin(0.0, 50.0, 0.5, "ct"),
            12.0 / 50.0,
            Continuous
        ),
        (10, S, "Width", PCT, 0.7, Continuous),
    ]
);
param_table!(
    SAMPLER_SPECS = [
        (
            0,
            R,
            "Root MIDI",
            lin(0.0, 127.0, 1.0, ""),
            60.0 / 127.0,
            OnTrigger
        ),
        (1, T, "Coarse", semi(-48, 48), 0.5, Continuous),
        (2, F, "Fine", lin(-100.0, 100.0, 1.0, "ct"), 0.5, Continuous),
        (
            3,
            S,
            "Start",
            lin(0.0, SAMPLER_FRAME_HORIZON, 100.0, "fr"),
            0.0,
            OnTrigger
        ),
        (
            4,
            E,
            "End",
            lin(0.0, SAMPLER_FRAME_HORIZON, 100.0, "fr"),
            0.0,
            OnTrigger
        ),
        (
            5,
            M,
            "Loop Mode",
            ValueScale::Choice(&["One-Shot / Off", "Forward Loop", "Ping-Pong"]),
            0.0,
            Structural
        ),
        (
            6,
            A,
            "Loop Start",
            lin(0.0, SAMPLER_FRAME_HORIZON, 100.0, "fr"),
            0.0,
            OnTrigger
        ),
        (
            7,
            B,
            "Loop End",
            lin(0.0, SAMPLER_FRAME_HORIZON, 100.0, "fr"),
            0.0,
            OnTrigger
        ),
        (
            8,
            X,
            "Loop XFade",
            lin(0.0, 100.0, 1.0, "ms"),
            0.04,
            Structural
        ),
        (9, O, "One-Shot", ValueScale::Bool, 1.0, Structural),
        (10, V, "Level", PCT, 1.0, Continuous),
    ]
);
param_table!(
    NOISE_SPECS = [
        (
            0,
            C,
            "Color",
            ValueScale::Choice(&["White", "Pink"]),
            0.0,
            OnTrigger
        ),
        (1, I, "Highpass", hz(20.0, 18_000.0), 0.0, Continuous),
        (2, O, "Lowpass", hz(20.0, 20_000.0), 1.0, Continuous),
        (3, V, "Level", PCT, 0.5, Continuous),
    ]
);
param_table!(
    AUDIO_IN_SPECS = [
        (
            0,
            M,
            "Input Mode",
            ValueScale::Choice(&["Stereo", "Mono Left", "Mono Right"]),
            0.0,
            Structural
        ),
        (
            1,
            G,
            "Gain",
            ValueScale::DbFader,
            CHANNEL_GAIN_UNITY_NORM,
            Continuous
        ),
        (2, P, "Pan", BIP_PCT, 0.5, Continuous),
    ]
);
param_table!(
    ENV_SPECS = [
        (
            0,
            M,
            "Mode",
            ValueScale::Choice(&["ADSR", "Hold-Decay"]),
            0.0,
            OnTrigger
        ),
        (
            1,
            A,
            "Attack",
            log_scale(0.1, 10_000.0, "ms"),
            0.320_412,
            OnTrigger
        ),
        (2, O, "Hold", lin(0.0, 500.0, 5.0, "ms"), 0.0, OnTrigger),
        (
            3,
            D,
            "Decay",
            log_scale(1.0, 20_000.0, "ms"),
            0.557_526_9,
            OnTrigger
        ),
        (4, S, "Sustain", PCT, 0.7, Continuous),
        (
            5,
            R,
            "Release",
            log_scale(1.0, 20_000.0, "ms"),
            0.524_356_4,
            OnTrigger
        ),
        (
            6,
            T,
            "Trigger",
            ValueScale::Choice(&["Gate", "One-shot"]),
            0.0,
            OnTrigger
        ),
        (
            7,
            P,
            "Pre-Delay",
            lin(0.0, 500.0, 5.0, "ms"),
            0.0,
            OnTrigger
        ),
        (8, B, "Bursts", lin(1.0, 8.0, 1.0, ""), 0.0, OnTrigger),
        (
            9,
            W,
            "Burst Space",
            lin(2.0, 50.0, 1.0, "ms"),
            8.0 / 48.0,
            OnTrigger
        ),
    ]
);
param_table!(
    LFO_SPECS = [
        (
            0,
            S,
            "Shape",
            ValueScale::Choice(&["Sine", "Triangle", "Saw", "Square", "Sample/Hold"]),
            0.0,
            OnTrigger
        ),
        (1, R, "Rate", hz(0.01, 40.0), 0.555_237_8, Continuous),
        (2, Y, "Sync", ValueScale::Bool, 0.0, OnTrigger),
        (
            3,
            D,
            "Division",
            ValueScale::Choice(LFO_DIVISION_LABELS),
            9.0 / 11.0,
            OnTrigger
        ),
        (4, T, "Retrigger", ValueScale::Bool, 1.0, OnTrigger),
        (5, B, "Bipolar", ValueScale::Bool, 1.0, OnTrigger),
    ]
);
param_table!(
    FILTER_SPECS = [
        (
            0,
            M,
            "Mode",
            ValueScale::Choice(&["Low-pass", "Band-pass", "High-pass", "Acid LP", "LP 6dB"]),
            0.0,
            OnTrigger
        ),
        (1, C, "Cutoff", hz(20.0, 20_000.0), 0.848_022_7, Continuous),
        (
            2,
            R,
            "Resonance",
            lin(0.0, 0.95, 0.01, ""),
            0.12 / 0.95,
            Continuous
        ),
        (3, D, "Drive", PCT, 0.0, Continuous),
        (4, T, "Key Track", PCT, 0.0, Continuous),
        (5, V, "Vel Mod", lin(0.0, 4.0, 0.05, "oct"), 0.0, Continuous),
        (6, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    DRIVE_SPECS = [
        (
            0,
            M,
            "Mode",
            ValueScale::Choice(&["Tape", "Hard Clip", "Fold"]),
            0.0,
            OnTrigger
        ),
        (1, D, "Drive", PCT, 0.35, Continuous),
        (2, A, "Asymmetry", BIP_PCT, 0.5, Continuous),
        (
            3,
            T,
            "Tone",
            hz(DRIVE_MIN_TONE_HZ, DRIVE_MAX_TONE_HZ),
            0.880_787_5,
            Continuous
        ),
        (
            4,
            O,
            "Output",
            db(DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB, 0.5),
            -DRIVE_MIN_OUTPUT_DB / (DRIVE_MAX_OUTPUT_DB - DRIVE_MIN_OUTPUT_DB),
            Continuous
        ),
        (5, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    LOFI_SPECS = [
        (
            0,
            B,
            "Bits",
            lin(LOFI_MIN_BITS, LOFI_MAX_BITS, 0.5, "bit"),
            (12.0 - LOFI_MIN_BITS) / (LOFI_MAX_BITS - LOFI_MIN_BITS),
            Continuous
        ),
        (
            1,
            R,
            "Clock",
            hz(LOFI_MIN_RATE_HZ, LOFI_MAX_RATE_HZ),
            0.759_305_8,
            Continuous
        ),
        (2, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    RESONATOR_SPECS = [
        (
            0,
            M,
            "Mode",
            ValueScale::Choice(&["String", "Bar", "Membrane", "Plate"]),
            0.0,
            OnTrigger
        ),
        (
            1,
            P,
            "Pitch Track",
            ValueScale::Choice(&["Chromatic", "Fixed"]),
            0.0,
            OnTrigger
        ),
        (2, T, "Tune", semi(-48, 48), 0.5, Continuous),
        (3, F, "Fine", lin(-100.0, 100.0, 1.0, "ct"), 0.5, Continuous),
        (
            4,
            Z,
            "Fixed Freq",
            hz(RESONATOR_MIN_HZ, RESONATOR_MAX_HZ),
            0.483_207_2,
            Continuous
        ),
        (5, S, "Structure", PCT, 0.5, Continuous),
        (
            6,
            D,
            "Decay",
            log_scale(RESONATOR_MIN_DECAY_MS, RESONATOR_MAX_DECAY_MS, "ms"),
            0.652_054_2,
            Continuous
        ),
        (7, B, "Brightness", PCT, 0.65, Continuous),
        (8, O, "Position", PCT, 0.35, Continuous),
        (9, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    VCA_SPECS = [
        (0, G, "Gain", lin(0.0, 2.0, 0.02, ""), 0.5, Continuous),
        (1, B, "Bias", PCT, 0.0, Continuous),
    ]
);

impl_dsp_node_spec!(VcoModule, |_: &Self| "VCO", VCO_SPECS, |m: &Self| ModuleKind::Vco(*m).validate(), {
    0 => choice waveform(Waveform), 1 => f32 tune_semitones, 2 => f32 fine_cents,
    3 => f32 pulse_width, 4 => f32 phase_deg, 5 => f32 level,
    6 => choice pitch_tracking(PitchTracking), 7 => f32 fixed_hz,
    8 => u8 unison_voices, 9 => f32 unison_detune_cents, 10 => f32 unison_width,
});
impl_dsp_node_spec!(NoiseModule, |_: &Self| "Noise", NOISE_SPECS, |m: &Self| ModuleKind::Noise(*m).validate(), {
    0 => choice color(NoiseColor), 1 => f32 highpass_hz, 2 => f32 lowpass_hz, 3 => f32 level,
});
impl_dsp_node_spec!(AudioInSpec, |_: &Self| "Audio In", AUDIO_IN_SPECS, |m: &Self| {
    ensure!(
        m.gain.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&m.gain)
            && m.pan.is_finite() && (-1.0..=1.0).contains(&m.pan),
        "AudioIn gain ({}) or pan ({}) out of bounds",
        m.gain,
        m.pan
    );
    Ok(())
}, {
    0 => choice mode(AudioInputMode), 1 => f32 gain, 2 => f32 pan,
});
impl_dsp_node_spec!(EnvModule, |_: &Self| "Env", ENV_SPECS, |m: &Self| ModuleKind::Env(*m).validate(), {
    0 => choice mode(EnvMode), 1 => f32 attack_ms, 2 => f32 hold_ms, 3 => f32 decay_ms,
    4 => f32 sustain, 5 => f32 release_ms, 6 => choice trigger_mode(TriggerMode),
    7 => f32 delay_ms, 8 => u8 bursts, 9 => f32 burst_spacing_ms,
});
impl_dsp_node_spec!(FilterModule, |_: &Self| "Filter", FILTER_SPECS, |m: &Self| ModuleKind::Filter(*m).validate(), {
    0 => choice mode(FilterMode), 1 => f32 cutoff_hz, 2 => f32 resonance, 3 => f32 drive,
    4 => f32 key_tracking, 5 => f32 vel_amount, 6 => f32 mix,
});
impl_dsp_node_spec!(DriveModule, |_: &Self| "Drive", DRIVE_SPECS, |m: &Self| ModuleKind::Drive(*m).validate(), {
    0 => choice mode(DriveMode), 1 => f32 drive, 2 => f32 asymmetry,
    3 => f32 tone_hz, 4 => f32 output_db, 5 => f32 mix,
});
impl_dsp_node_spec!(LoFiModule, |_: &Self| "Lo-Fi", LOFI_SPECS, |m: &Self| ModuleKind::LoFi(*m).validate(), {
    0 => f32 bits, 1 => f32 rate_hz, 2 => f32 mix,
});
impl_dsp_node_spec!(ResonatorModule, |_: &Self| "Resonator", RESONATOR_SPECS, |m: &Self| ModuleKind::Resonator(*m).validate(), {
    0 => choice mode(ResonatorMode), 1 => choice pitch_tracking(PitchTracking),
    2 => f32 tune_semitones, 3 => f32 fine_cents, 4 => f32 fixed_hz, 5 => f32 structure,
    6 => f32 decay_ms, 7 => f32 brightness, 8 => f32 position, 9 => f32 mix,
});
impl_dsp_node_spec!(VcaModule, |_: &Self| "VCA", VCA_SPECS, |m: &Self| ModuleKind::Vca(*m).validate(), {
    0 => f32 gain, 1 => f32 bias,
});

impl NodeSpec for SamplerModule {
    fn kind_label(&self) -> &'static str {
        "Sampler"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        SAMPLER_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(f32::from(self.root_midi)),
            1 => Some(f32::from(self.coarse_semitones)),
            2 => Some(self.fine_cents),
            3 => Some(self.sample_start as f32),
            4 => Some(self.sample_end as f32),
            5 => Some(self.loop_mode.to_index() as f32),
            6 => Some(self.loop_start as f32),
            7 => Some(self.loop_end as f32),
            8 => Some(self.loop_xfade_ms),
            9 => Some(f32::from(u8::from(self.one_shot))),
            10 => Some(self.level),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => self.root_midi = v.round().clamp(0.0, 127.0) as u8,
            1 => self.coarse_semitones = v.round() as i16,
            2 => self.fine_cents = v,
            3 => {
                let s = v.round().max(0.0) as usize;
                self.sample_start = if self.sample_end > 0 {
                    s.min(self.sample_end.saturating_sub(1))
                } else {
                    s
                };
            }
            4 => {
                let e = v.round().max(0.0) as usize;
                self.sample_end = if e == 0 {
                    0
                } else {
                    e.max(self.sample_start + 1)
                };
            }
            5 => self.loop_mode = SampleLoopMode::from_index(v.round().max(0.0) as usize),
            6 => {
                let s = v.round().max(0.0) as usize;
                self.loop_start = if self.loop_end > 0 {
                    s.min(self.loop_end.saturating_sub(1))
                } else {
                    s
                };
            }
            7 => {
                let e = v.round().max(0.0) as usize;
                self.loop_end = if e == 0 {
                    0
                } else {
                    e.max(self.loop_start + 1)
                };
            }
            8 => self.loop_xfade_ms = v,
            9 => self.one_shot = v >= 0.5,
            10 => self.level = v,
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ModuleKind::Sampler(self.clone()).validate()?;
        if self.sample_end > 0 && self.sample_start >= self.sample_end {
            bail!(
                "Sampler sample_start ({}) must be < sample_end ({}) when sample_end > 0",
                self.sample_start,
                self.sample_end
            );
        }
        if self.loop_end > 0 && self.loop_start >= self.loop_end {
            bail!(
                "Sampler loop_start ({}) must be < loop_end ({}) when loop_end > 0",
                self.loop_start,
                self.loop_end
            );
        }
        Ok(())
    }
}

impl NodeSpec for LfoModule {
    fn kind_label(&self) -> &'static str {
        "LFO"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        LFO_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(self.shape.to_index() as f32),
            1 => Some(self.rate_hz),
            2 => Some(f32::from(u8::from(self.sync))),
            3 => Some(
                LFO_DIVISIONS
                    .iter()
                    .position(|&d| (d - self.division_steps).abs() < 1e-4)
                    .unwrap_or(9) as f32,
            ),
            4 => Some(f32::from(u8::from(self.retrigger))),
            5 => Some(f32::from(u8::from(self.bipolar))),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => self.shape = LfoShape::from_index(v.round().max(0.0) as usize),
            1 => self.rate_hz = v,
            2 => self.sync = v >= 0.5,
            3 => {
                self.division_steps =
                    LFO_DIVISIONS[(v.round().max(0.0) as usize).min(LFO_DIVISIONS.len() - 1)]
            }
            4 => self.retrigger = v >= 0.5,
            5 => self.bipolar = v >= 0.5,
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ModuleKind::Lfo(*self).validate()
    }
}
