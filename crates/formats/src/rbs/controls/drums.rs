//! Declarative TR-808 & TR-909 voice selector, Snare Tone/Snappy, and per-zone control tables.

use super::super::calibration::{
    rbs_808_bd_cutoff_hz, rbs_808_bd_decay_ms, rbs_808_cy_cutoff_hz, rbs_808_cy_decay_ms,
    rbs_808_oh_decay_ms, rbs_808_sd_cutoff_hz, rbs_808_sd_snappy_noise, rbs_808_tom_tune,
    rbs_909_bd_attack_noise, rbs_909_bd_decay_ms, rbs_909_bd_tune, rbs_909_ch_decay_ms,
    rbs_909_oh_decay_ms, rbs_909_pitch_tune, rbs_909_sd_cutoff_hz, rbs_909_sd_snappy_noise,
    rbs_909_sd_tune, rbs_909_tom_decay_ms, rbs_presence_cutoff_hz, rbs_sample_decay_ms,
    rbs_zone_vca_gain, TR808_CY_SYNTH_DECAY_SCALE, TR808_OH_SYNTH_DECAY_SCALE,
};
use cadence_core::rack::drum_midi;

#[derive(Clone, Copy, Debug)]
pub(in crate::rbs) struct Tr808SelectorSpec {
    pub ctrl: u8,
    pub pattern_col: usize,
    pub primary_midi: u8,
    pub alt_midi: u8,
    pub alt_label: &'static str,
    pub alt_preset_id: &'static str,
    pub tune_ctrl: Option<u8>,
}

/// ReBirth TR-808 voice selector switches (`0` UP = Alt `LC/MC/HC/CL/MA`, `!= 0` DN = Primary `LT/MT/HT/RS/CP`).
pub(in crate::rbs) const TR808_SELECTOR_SPECS: [Tr808SelectorSpec; 5] = [
    Tr808SelectorSpec {
        ctrl: 11,
        pattern_col: 3,
        primary_midi: drum_midi::LT,
        alt_midi: drum_midi::LC,
        alt_label: "LC",
        alt_preset_id: "tr-808-lc",
        tune_ctrl: Some(10),
    },
    Tr808SelectorSpec {
        ctrl: 14,
        pattern_col: 4,
        primary_midi: drum_midi::MT,
        alt_midi: drum_midi::MC,
        alt_label: "MC",
        alt_preset_id: "tr-808-mc",
        tune_ctrl: Some(13),
    },
    Tr808SelectorSpec {
        ctrl: 17,
        pattern_col: 5,
        primary_midi: drum_midi::HT,
        alt_midi: drum_midi::HC,
        alt_label: "HC",
        alt_preset_id: "tr-808-hc",
        tune_ctrl: Some(16),
    },
    Tr808SelectorSpec {
        ctrl: 19,
        pattern_col: 6,
        primary_midi: drum_midi::RS,
        alt_midi: drum_midi::CL,
        alt_label: "CL",
        alt_preset_id: "tr-808-cl",
        tune_ctrl: None,
    },
    Tr808SelectorSpec {
        ctrl: 21,
        pattern_col: 7,
        primary_midi: drum_midi::CP,
        alt_midi: drum_midi::MA,
        alt_label: "MA",
        alt_preset_id: "tr-808-ma",
        tune_ctrl: None,
    },
];

#[derive(Clone, Copy)]
pub(in crate::rbs) enum DrumZoneParamKind {
    Gain {
        trim_db: f32,
    },
    Cutoff {
        curve: fn(u8, bool) -> f32,
    },
    Decay {
        curve: fn(u8) -> f32,
        synth_scale: Option<f32>,
    },
    Tune {
        curve: fn(u8) -> f32,
    },
    NoiseOrPresence {
        synth_noise: fn(u8) -> f32,
    },
}

#[derive(Clone, Copy)]
pub(in crate::rbs) struct DrumZoneControlSpec {
    pub midi: u8,
    pub alt_midi: Option<u8>,
    pub label: &'static str,
    pub alt_label: Option<&'static str>,
    pub ctrl: u8,
    pub param_tag: &'static str,
    pub kind: DrumZoneParamKind,
}

const fn dz(
    midi: u8,
    label: &'static str,
    ctrl: u8,
    param_tag: &'static str,
    kind: DrumZoneParamKind,
) -> DrumZoneControlSpec {
    DrumZoneControlSpec {
        midi,
        alt_midi: None,
        label,
        alt_label: None,
        ctrl,
        param_tag,
        kind,
    }
}

const fn dz_alt(
    midi: u8,
    alt_midi: u8,
    label: &'static str,
    alt_label: &'static str,
    ctrl: u8,
    param_tag: &'static str,
    kind: DrumZoneParamKind,
) -> DrumZoneControlSpec {
    DrumZoneControlSpec {
        midi,
        alt_midi: Some(alt_midi),
        label,
        alt_label: Some(alt_label),
        ctrl,
        param_tag,
        kind,
    }
}

impl DrumZoneControlSpec {
    pub(in crate::rbs) fn native_value(self, is_sample: bool, raw: u8) -> f32 {
        match self.kind {
            DrumZoneParamKind::Gain { trim_db } => rbs_zone_vca_gain(raw, trim_db),
            DrumZoneParamKind::Cutoff { curve } => curve(raw, is_sample),
            DrumZoneParamKind::Decay { curve, synth_scale } => {
                let ms = curve(raw);
                if is_sample {
                    rbs_sample_decay_ms(ms)
                } else {
                    match synth_scale {
                        Some(scale) => (ms * scale).clamp(10.0, 10_000.0),
                        None => ms,
                    }
                }
            }
            DrumZoneParamKind::Tune { curve } => curve(raw),
            DrumZoneParamKind::NoiseOrPresence { synth_noise } => {
                if is_sample {
                    rbs_presence_cutoff_hz(raw)
                } else {
                    synth_noise(raw)
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::rbs) struct DrumSdPairSpec {
    pub tone_ctrl: u8,
    pub snappy_ctrl: u8,
    pub cutoff_fn: fn(u8, bool) -> f32,
    pub snappy_noise_fn: fn(u8) -> f32,
    pub static_tone_tune_range: Option<f32>,
    pub static_synth_tone_decay: Option<(f32, f32)>,
}

pub(in crate::rbs) const TR808_SD_PAIR: DrumSdPairSpec = DrumSdPairSpec {
    tone_ctrl: 7,
    snappy_ctrl: 8,
    cutoff_fn: rbs_808_sd_cutoff_hz,
    snappy_noise_fn: rbs_808_sd_snappy_noise,
    static_tone_tune_range: Some(4.0),
    static_synth_tone_decay: None,
};

pub(in crate::rbs) const TR909_SD_PAIR: DrumSdPairSpec = DrumSdPairSpec {
    tone_ctrl: 9,
    snappy_ctrl: 10,
    cutoff_fn: rbs_909_sd_cutoff_hz,
    snappy_noise_fn: rbs_909_sd_snappy_noise,
    static_tone_tune_range: None,
    static_synth_tone_decay: Some((55.0, 115.0)),
};

pub(in crate::rbs) const TR808_ZONE_CONTROLS: &[DrumZoneControlSpec] = &[
    dz(
        drum_midi::BD,
        "BD",
        4,
        "Cutoff",
        DrumZoneParamKind::Cutoff {
            curve: rbs_808_bd_cutoff_hz,
        },
    ),
    dz(
        drum_midi::CY_OR_RD,
        "CY",
        24,
        "Cutoff",
        DrumZoneParamKind::Cutoff {
            curve: rbs_808_cy_cutoff_hz,
        },
    ),
    dz(
        drum_midi::BD,
        "BD",
        5,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_808_bd_decay_ms,
            synth_scale: None,
        },
    ),
    dz(
        drum_midi::OH,
        "OH",
        27,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_808_oh_decay_ms,
            synth_scale: Some(TR808_OH_SYNTH_DECAY_SCALE),
        },
    ),
    dz(
        drum_midi::CY_OR_RD,
        "CY",
        25,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_808_cy_decay_ms,
            synth_scale: Some(TR808_CY_SYNTH_DECAY_SCALE),
        },
    ),
    dz_alt(
        drum_midi::LT,
        drum_midi::LC,
        "LT",
        "LC",
        10,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_808_tom_tune,
        },
    ),
    dz_alt(
        drum_midi::MT,
        drum_midi::MC,
        "MT",
        "MC",
        13,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_808_tom_tune,
        },
    ),
    dz_alt(
        drum_midi::HT,
        drum_midi::HC,
        "HT",
        "HC",
        16,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_808_tom_tune,
        },
    ),
    dz(
        drum_midi::BD,
        "BD",
        3,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 2.5 },
    ),
    dz(
        drum_midi::SD,
        "SD",
        6,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 1.0 },
    ),
    dz_alt(
        drum_midi::LT,
        drum_midi::LC,
        "LT",
        "LC",
        9,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz_alt(
        drum_midi::MT,
        drum_midi::MC,
        "MT",
        "MC",
        12,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz_alt(
        drum_midi::HT,
        drum_midi::HC,
        "HT",
        "HC",
        15,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz_alt(
        drum_midi::RS,
        drum_midi::CL,
        "RS",
        "CL",
        18,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.0 },
    ),
    dz(
        drum_midi::CH,
        "CH",
        28,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.8 },
    ),
    dz_alt(
        drum_midi::CP,
        drum_midi::MA,
        "CP",
        "MA",
        20,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz(
        drum_midi::CB_OR_CR,
        "CB",
        22,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.0 },
    ),
    dz(
        drum_midi::CY_OR_RD,
        "CY",
        23,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.8 },
    ),
    dz(
        drum_midi::OH,
        "OH",
        26,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.5 },
    ),
];

pub(in crate::rbs) const TR909_ZONE_CONTROLS: &[DrumZoneControlSpec] = &[
    dz(
        drum_midi::BD,
        "BD",
        5,
        "Attack",
        DrumZoneParamKind::NoiseOrPresence {
            synth_noise: rbs_909_bd_attack_noise,
        },
    ),
    dz(
        drum_midi::BD,
        "BD",
        6,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_909_bd_decay_ms,
            synth_scale: None,
        },
    ),
    dz(
        drum_midi::OH,
        "OH",
        24,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_909_oh_decay_ms,
            synth_scale: Some(1.0),
        },
    ),
    dz(
        drum_midi::CH,
        "CH",
        23,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_909_ch_decay_ms,
            synth_scale: Some(1.0),
        },
    ),
    dz(
        drum_midi::LT,
        "LT",
        13,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_909_tom_decay_ms,
            synth_scale: None,
        },
    ),
    dz(
        drum_midi::MT,
        "MT",
        16,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_909_tom_decay_ms,
            synth_scale: None,
        },
    ),
    dz(
        drum_midi::HT,
        "HT",
        19,
        "Decay",
        DrumZoneParamKind::Decay {
            curve: rbs_909_tom_decay_ms,
            synth_scale: None,
        },
    ),
    dz(
        drum_midi::BD,
        "BD",
        4,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_bd_tune,
        },
    ),
    dz(
        drum_midi::SD,
        "SD",
        8,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_sd_tune,
        },
    ),
    dz(
        drum_midi::LT,
        "LT",
        12,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_pitch_tune,
        },
    ),
    dz(
        drum_midi::MT,
        "MT",
        15,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_pitch_tune,
        },
    ),
    dz(
        drum_midi::HT,
        "HT",
        18,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_pitch_tune,
        },
    ),
    dz(
        drum_midi::CB_OR_CR,
        "CR",
        26,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_pitch_tune,
        },
    ),
    dz(
        drum_midi::CY_OR_RD,
        "RD",
        28,
        "Tune",
        DrumZoneParamKind::Tune {
            curve: rbs_909_pitch_tune,
        },
    ),
    dz(
        drum_midi::BD,
        "BD",
        3,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 2.5 },
    ),
    dz(
        drum_midi::SD,
        "SD",
        7,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 1.0 },
    ),
    dz(
        drum_midi::LT,
        "LT",
        11,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz(
        drum_midi::MT,
        "MT",
        14,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz(
        drum_midi::HT,
        "HT",
        17,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz(
        drum_midi::RS,
        "RS",
        20,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.0 },
    ),
    dz(
        drum_midi::CH,
        "CH",
        22,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.8 },
    ),
    dz(
        drum_midi::CP,
        "CP",
        21,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: 0.5 },
    ),
    dz(
        drum_midi::CB_OR_CR,
        "CR",
        25,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.5 },
    ),
    dz(
        drum_midi::CY_OR_RD,
        "RD",
        27,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.8 },
    ),
    dz(
        drum_midi::OH,
        "OH",
        22,
        "Gain",
        DrumZoneParamKind::Gain { trim_db: -1.5 },
    ),
];
