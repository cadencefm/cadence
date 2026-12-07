//! Single Point of Truth for ReBirth RB-338 device tracks, controller IDs, validation ranges,
//! and declarative static/automation control tables across TB-303, Mixer, PCF, and Compressor.

mod drums;

pub(super) use drums::{
    DrumSdPairSpec, DrumZoneControlSpec, DrumZoneParamKind, Tr808SelectorSpec, TR808_SD_PAIR,
    TR808_SELECTOR_SPECS, TR808_ZONE_CONTROLS, TR909_SD_PAIR, TR909_ZONE_CONTROLS,
};

use super::calibration::{
    norm_node_param, norm_wire_amount, rbs_303_accent, rbs_303_cutoff_hz, rbs_303_decay_ms,
    rbs_303_decay_ms_for_mode, rbs_303_env_mod_wire_amount, rbs_303_resonance, rbs_303_tune,
    rbs_303_waveform_f32, rbs_comp_ratio, rbs_comp_threshold_db, rbs_pcf_cutoff_hz,
    rbs_pcf_filter_mode_f32, rbs_pcf_resonance,
};
use cadence_core::graph::{
    BusSpec, NodeBody, ParamId, ParamTarget, TransformOp, WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::{CompressorPatch, DelayPatch};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, NoiseModule, SamplerModule, VcaModule, VcoModule,
};

// ---------------------------------------------------------------------------
// Graph Node ParamId Aliases (composed directly from `cadence_core` SPOTs)
// ---------------------------------------------------------------------------

pub(super) const VCO_PARAM_WAVEFORM: ParamId = VcoModule::PARAM_WAVEFORM;
pub(super) const VCO_PARAM_TUNE: ParamId = VcoModule::PARAM_TUNE;

pub(super) const SAMPLER_PARAM_COARSE: ParamId = SamplerModule::PARAM_COARSE;
pub(super) const NOISE_PARAM_LEVEL: ParamId = NoiseModule::PARAM_LEVEL;
pub(super) const ENV_PARAM_DECAY: ParamId = EnvModule::PARAM_DECAY;

pub(super) const FILTER_PARAM_MODE: ParamId = FilterModule::PARAM_MODE;
pub(super) const FILTER_PARAM_CUTOFF: ParamId = FilterModule::PARAM_CUTOFF;
pub(super) const FILTER_PARAM_RESONANCE: ParamId = FilterModule::PARAM_RESONANCE;
pub(super) const FILTER_PARAM_VEL_MOD: ParamId = FilterModule::PARAM_VEL_AMOUNT;
pub(super) const FILTER_PARAM_MIX: ParamId = FilterModule::PARAM_MIX;

pub(super) const DRIVE_PARAM_DRIVE: ParamId = DriveModule::PARAM_DRIVE;
pub(super) const DRIVE_PARAM_TONE: ParamId = DriveModule::PARAM_TONE;
pub(super) const DRIVE_PARAM_OUTPUT: ParamId = DriveModule::PARAM_OUTPUT;
pub(super) const DRIVE_PARAM_MIX: ParamId = DriveModule::PARAM_MIX;

pub(super) const VCA_PARAM_GAIN: ParamId = VcaModule::PARAM_GAIN;

pub(super) const COMP_PARAM_THRESHOLD: ParamId = CompressorPatch::PARAM_THRESHOLD;
pub(super) const COMP_PARAM_RATIO: ParamId = CompressorPatch::PARAM_RATIO;
pub(super) const COMP_PARAM_MIX: ParamId = CompressorPatch::PARAM_MIX;

pub(super) const DELAY_PARAM_TIME: ParamId = DelayPatch::PARAM_TIME;
pub(super) const DELAY_PARAM_FEEDBACK: ParamId = DelayPatch::PARAM_FEEDBACK;

pub(super) const BUS_PARAM_GAIN: ParamId = BusSpec::PARAM_GAIN;
pub(super) const BUS_PARAM_PAN: ParamId = BusSpec::PARAM_PAN;

pub(super) const TX_TRANSPOSE_PARAM_AMOUNT: ParamId = TransformOp::PARAM_TRANSPOSE_AMOUNT;

/// Automation segment interpolation style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InterpMode {
    Hold,
    Linear,
}

// ---------------------------------------------------------------------------
// Canonical ReBirth automation track indices (`RbsSong::tracks[0..9]`)
// ---------------------------------------------------------------------------

pub(super) const TRACK_MIXER: usize = 0;
pub(super) const TRACK_303_A: usize = 1;
pub(super) const TRACK_808: usize = 3;
pub(super) const TRACK_909: usize = 4;
pub(super) const TRACK_DELAY: usize = 5;
pub(super) const TRACK_DIST: usize = 6;
pub(super) const TRACK_PCF: usize = 7;
pub(super) const TRACK_COMP: usize = 8;

// ---------------------------------------------------------------------------
// Mixer Track 0 & Device Controller IDs
// ---------------------------------------------------------------------------

pub(super) const MIXER_CTRL_MASTER_LEVEL: u8 = 0;
pub(super) const MIXER_CTRL_COMP_TARGET: u8 = 1;
pub(super) const MIXER_CTRL_PCF_TARGET: u8 = 2;

#[inline]
pub(super) const fn mixer_ch_enable_ctrl(ch: usize) -> u8 {
    5 + 6 * (ch as u8)
}

#[inline]
pub(super) const fn mixer_ch_level_ctrl(ch: usize) -> u8 {
    6 + 6 * (ch as u8)
}

#[inline]
pub(super) const fn mixer_ch_pan_ctrl(ch: usize) -> u8 {
    7 + 6 * (ch as u8)
}

#[inline]
pub(super) const fn mixer_ch_send_ctrl(ch: usize) -> u8 {
    8 + 6 * (ch as u8)
}

#[inline]
pub(super) const fn mixer_ch_dist_ctrl(ch: usize) -> u8 {
    9 + 6 * (ch as u8)
}

#[inline]
pub(super) const fn is_mixer_ch_enable_ctrl(ctrl: u8) -> bool {
    matches!(ctrl, 5 | 11 | 17 | 23)
}

pub(super) const DEV_CTRL_ENABLE: u8 = 0;
pub(super) const DEV_CTRL_PATTERN: u8 = 1;
pub(super) const DRUM_CTRL_ACCENT: u8 = 2;
pub(super) const TR909_CTRL_FLAM: u8 = 29;

pub(super) const DELAY_CTRL_ENABLE: u8 = 0;
pub(super) const DELAY_CTRL_STEPS: u8 = 1;
pub(super) const DELAY_CTRL_MODE: u8 = 2;
pub(super) const DELAY_CTRL_FEEDBACK: u8 = 3;
pub(super) const DELAY_CTRL_PAN: u8 = 4;

pub(super) const DIST_CTRL_ENABLE: u8 = 0;
pub(super) const DIST_CTRL_AMOUNT: u8 = 1;
pub(super) const DIST_CTRL_SHAPE: u8 = 2;

pub(super) const PCF_CTRL_ENABLE: u8 = 0;
pub(super) const PCF_CTRL_FREQ: u8 = 1;
pub(super) const PCF_CTRL_RES: u8 = 2;
pub(super) const PCF_CTRL_AMOUNT: u8 = 3;
pub(super) const PCF_CTRL_WAVE: u8 = 4;
pub(super) const PCF_CTRL_DECAY: u8 = 5;
pub(super) const PCF_CTRL_MODE: u8 = 6;

pub(super) const COMP_CTRL_ENABLE: u8 = 0;
pub(super) const COMP_CTRL_AMOUNT: u8 = 1;
pub(super) const COMP_CTRL_THRESHOLD: u8 = 2;

/// Validate `(track, ctrl, val)` against ReBirth RB-338's authoritative controller ranges.
pub(super) fn valid_track_event(track: usize, ctrl: u8, val: u8) -> bool {
    match track {
        TRACK_MIXER => match ctrl {
            MIXER_CTRL_MASTER_LEVEL => val <= 127,
            MIXER_CTRL_COMP_TARGET => val <= 5,
            MIXER_CTRL_PCF_TARGET => val <= 4,
            5 | 11 | 17 | 23 => val <= 1,
            6 | 7 | 8 | 12 | 13 | 14 | 18 | 19 | 20 | 24 | 25 | 26 => val <= 127,
            9 | 15 | 21 | 27 => val <= 1,
            _ => false,
        },
        1 | 2 => match ctrl {
            DEV_CTRL_ENABLE | 8 => val <= 1,
            DEV_CTRL_PATTERN => val <= 31,
            2..=7 => val <= 127,
            _ => false,
        },
        TRACK_808 => match ctrl {
            DEV_CTRL_ENABLE => val <= 1,
            DEV_CTRL_PATTERN => val <= 31,
            2..=28 => val <= 127,
            _ => false,
        },
        TRACK_909 => match ctrl {
            DEV_CTRL_ENABLE => val <= 1,
            DEV_CTRL_PATTERN => val <= 31,
            2..=29 => val <= 127,
            _ => false,
        },
        TRACK_DELAY => match ctrl {
            DELAY_CTRL_ENABLE | DELAY_CTRL_MODE => val <= 1,
            DELAY_CTRL_STEPS => (1..=32).contains(&val),
            DELAY_CTRL_FEEDBACK | DELAY_CTRL_PAN => val <= 127,
            _ => false,
        },
        TRACK_DIST | TRACK_COMP => match ctrl {
            0 => val <= 1,
            1 | 2 => val <= 127,
            _ => false,
        },
        TRACK_PCF => match ctrl {
            PCF_CTRL_ENABLE | PCF_CTRL_MODE => val <= 1,
            1..=5 => val <= 127,
            _ => false,
        },
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// TB-303 Declarative Control Table
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tb303TargetKind {
    Cutoff,
    Resonance,
    EnvMod,
    FilterDecay,
    Accent,
    Tune,
    Waveform,
}

#[derive(Clone, Copy)]
pub(super) struct Tb303ControlSpec {
    pub ctrl: u8,
    pub label: &'static str,
    pub target: Tb303TargetKind,
    pub mode: InterpMode,
    pub to_native: fn(u8) -> f32,
}

impl Tb303ControlSpec {
    #[inline]
    pub(super) fn native(self, raw: u8, vintage: bool) -> f32 {
        if self.target == Tb303TargetKind::FilterDecay {
            rbs_303_decay_ms_for_mode(raw, vintage)
        } else {
            (self.to_native)(raw)
        }
    }

    pub(super) fn normalized(self, raw: u8, vintage: bool) -> f32 {
        let native = self.native(raw, vintage);
        match self.target {
            Tb303TargetKind::Cutoff => norm_node_param(
                &NodeBody::Filter(FilterModule::default()),
                FILTER_PARAM_CUTOFF,
                native,
            ),
            Tb303TargetKind::Resonance => norm_node_param(
                &NodeBody::Filter(FilterModule::default()),
                FILTER_PARAM_RESONANCE,
                native,
            ),
            Tb303TargetKind::EnvMod => norm_wire_amount(native),
            Tb303TargetKind::FilterDecay => norm_node_param(
                &NodeBody::Env(EnvModule::default()),
                ENV_PARAM_DECAY,
                native,
            ),
            Tb303TargetKind::Accent => norm_node_param(
                &NodeBody::Filter(FilterModule::default()),
                FILTER_PARAM_VEL_MOD,
                native,
            ),
            Tb303TargetKind::Tune => {
                norm_node_param(&NodeBody::Vco(VcoModule::default()), VCO_PARAM_TUNE, native)
            }
            Tb303TargetKind::Waveform => norm_node_param(
                &NodeBody::Vco(VcoModule::default()),
                VCO_PARAM_WAVEFORM,
                native,
            ),
        }
    }

    pub(super) fn resolve_target(self, rig: &super::tb303::Tb303Rig) -> ParamTarget {
        match self.target {
            Tb303TargetKind::Cutoff => ParamTarget::node(rig.filter_id, FILTER_PARAM_CUTOFF),
            Tb303TargetKind::Resonance => ParamTarget::node(rig.filter_id, FILTER_PARAM_RESONANCE),
            Tb303TargetKind::EnvMod => ParamTarget::wire(rig.env_to_filter_wire, WIRE_PARAM_AMOUNT),
            Tb303TargetKind::FilterDecay => ParamTarget::node(rig.filter_env_id, ENV_PARAM_DECAY),
            Tb303TargetKind::Accent => ParamTarget::node(rig.filter_id, FILTER_PARAM_VEL_MOD),
            Tb303TargetKind::Tune => ParamTarget::node(rig.vco_id, VCO_PARAM_TUNE),
            Tb303TargetKind::Waveform => ParamTarget::node(rig.vco_id, VCO_PARAM_WAVEFORM),
        }
    }
}

pub(super) const TB303_CONTROLS: [Tb303ControlSpec; 7] = [
    Tb303ControlSpec {
        ctrl: 3,
        label: "Cutoff",
        target: Tb303TargetKind::Cutoff,
        mode: InterpMode::Linear,
        to_native: rbs_303_cutoff_hz,
    },
    Tb303ControlSpec {
        ctrl: 4,
        label: "Res",
        target: Tb303TargetKind::Resonance,
        mode: InterpMode::Linear,
        to_native: rbs_303_resonance,
    },
    Tb303ControlSpec {
        ctrl: 5,
        label: "EnvMod",
        target: Tb303TargetKind::EnvMod,
        mode: InterpMode::Linear,
        to_native: rbs_303_env_mod_wire_amount,
    },
    Tb303ControlSpec {
        ctrl: 6,
        label: "Decay",
        target: Tb303TargetKind::FilterDecay,
        mode: InterpMode::Linear,
        to_native: rbs_303_decay_ms,
    },
    Tb303ControlSpec {
        ctrl: 7,
        label: "Accent",
        target: Tb303TargetKind::Accent,
        mode: InterpMode::Linear,
        to_native: rbs_303_accent,
    },
    Tb303ControlSpec {
        ctrl: 2,
        label: "Tune",
        target: Tb303TargetKind::Tune,
        mode: InterpMode::Hold,
        to_native: rbs_303_tune,
    },
    Tb303ControlSpec {
        ctrl: 8,
        label: "Wave",
        target: Tb303TargetKind::Waveform,
        mode: InterpMode::Hold,
        to_native: rbs_303_waveform_f32,
    },
];

// ---------------------------------------------------------------------------
// Shared Effect Declarative Control Tables (PCF Filter & Compressor)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(super) struct NodeParamControlSpec {
    pub ctrl: u8,
    pub label: &'static str,
    pub param: ParamId,
    pub mode: InterpMode,
    pub to_native: fn(u8) -> f32,
}

impl NodeParamControlSpec {
    #[inline]
    pub(super) fn normalized(self, sample_body: &NodeBody, raw: u8) -> f32 {
        norm_node_param(sample_body, self.param, (self.to_native)(raw))
    }
}

pub(super) const PCF_NODE_CONTROLS: [NodeParamControlSpec; 3] = [
    NodeParamControlSpec {
        ctrl: PCF_CTRL_FREQ,
        label: "PCF Freq",
        param: FILTER_PARAM_CUTOFF,
        mode: InterpMode::Linear,
        to_native: rbs_pcf_cutoff_hz,
    },
    NodeParamControlSpec {
        ctrl: PCF_CTRL_RES,
        label: "PCF Res",
        param: FILTER_PARAM_RESONANCE,
        mode: InterpMode::Linear,
        to_native: rbs_pcf_resonance,
    },
    NodeParamControlSpec {
        ctrl: PCF_CTRL_MODE,
        label: "PCF Mode",
        param: FILTER_PARAM_MODE,
        mode: InterpMode::Hold,
        to_native: rbs_pcf_filter_mode_f32,
    },
];

pub(super) const COMP_CONTROLS: [NodeParamControlSpec; 2] = [
    NodeParamControlSpec {
        ctrl: COMP_CTRL_AMOUNT,
        label: "Comp Ratio",
        param: COMP_PARAM_RATIO,
        mode: InterpMode::Linear,
        to_native: rbs_comp_ratio,
    },
    NodeParamControlSpec {
        ctrl: COMP_CTRL_THRESHOLD,
        label: "Comp Thresh",
        param: COMP_PARAM_THRESHOLD,
        mode: InterpMode::Linear,
        to_native: rbs_comp_threshold_db,
    },
];

#[inline]
pub(super) fn comp_sample_body() -> NodeBody {
    NodeBody::Compressor(CompressorPatch::default())
}
