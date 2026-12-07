//! Studio processors (`Eq`, `Compressor`, `Limiter`, `Chorus`, `Delay`, `Reverb`)
//! and console mixing buses (`BusSpec`, `BusRole`).

use super::{db, hz, impl_dsp_node_spec, lin, param_table, BIP_PCT, PCT};
use crate::dsp::gain::{CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN};
use crate::graph::ids::{NodeId, ParamId};
use crate::graph::nodes::NodeBody;
use crate::graph::params::{ChoiceEnum, ValueScale};
use crate::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
    MAX_INSERTS,
};
use anyhow::ensure;
use serde::{Deserialize, Serialize};

fn default_one() -> f32 {
    1.0
}
fn default_duck_release_ms() -> f32 {
    180.0
}
fn default_bus_duck_depth() -> f32 {
    0.75
}

const fn log_scale(min: f32, max: f32, unit: &'static str) -> ValueScale {
    ValueScale::Log { min, max, unit }
}

/// Console bus role (`Master` is the singular non-deletable project sink).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BusRole {
    #[default]
    Group,
    Return,
    Master,
}

/// True if `body` is a valid studio effect processor attachable to a [`BusSpec::inserts`] chain.
#[inline]
pub const fn is_bus_insert_body(body: &NodeBody) -> bool {
    matches!(
        body,
        NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
    )
}

/// Console mixing bus specification (`Gain` `-inf..+6 dB` console taper, `Pan`, `Width`, `Role`,
/// and an optional ordered owned insert chain).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusSpec {
    pub role: BusRole,
    #[serde(default = "default_one")]
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default = "default_one")]
    pub width: f32,
    #[serde(default = "default_duck_release_ms")]
    pub duck_release_ms: f32,
    #[serde(default = "default_bus_duck_depth")]
    pub duck_depth: f32,
    /// Ordered studio-effect nodes owned directly as this bus's pre-fader insert chain (`<= MAX_INSERTS`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inserts: Vec<NodeId>,
}

impl Default for BusSpec {
    fn default() -> Self {
        Self::group()
    }
}

impl BusSpec {
    pub const PARAM_GAIN: ParamId = ParamId(0);
    pub const PARAM_PAN: ParamId = ParamId(1);
    pub const PARAM_WIDTH: ParamId = ParamId(2);
    pub const PARAM_DUCK_RELEASE: ParamId = ParamId(3);
    pub const PARAM_DUCK_DEPTH: ParamId = ParamId(4);

    pub const fn group() -> Self {
        Self {
            role: BusRole::Group,
            gain: 1.0,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 180.0,
            duck_depth: 0.75,
            inserts: Vec::new(),
        }
    }

    pub const fn aux_return() -> Self {
        Self {
            role: BusRole::Return,
            gain: 1.0,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 180.0,
            duck_depth: 0.75,
            inserts: Vec::new(),
        }
    }

    pub const fn master() -> Self {
        Self {
            role: BusRole::Master,
            gain: 1.0,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 180.0,
            duck_depth: 0.75,
            inserts: Vec::new(),
        }
    }
}

impl EqPatch {
    pub const PARAM_HPF: ParamId = ParamId(0);
    pub const PARAM_LOW: ParamId = ParamId(1);
    pub const PARAM_MID: ParamId = ParamId(2);
    pub const PARAM_MID_FREQ: ParamId = ParamId(3);
    pub const PARAM_MID_Q: ParamId = ParamId(4);
    pub const PARAM_HIGH: ParamId = ParamId(5);
}

impl CompressorPatch {
    pub const PARAM_THRESHOLD: ParamId = ParamId(0);
    pub const PARAM_RATIO: ParamId = ParamId(1);
    pub const PARAM_ATTACK: ParamId = ParamId(2);
    pub const PARAM_RELEASE: ParamId = ParamId(3);
    pub const PARAM_MAKEUP: ParamId = ParamId(4);
    pub const PARAM_MIX: ParamId = ParamId(5);
}

impl LimiterPatch {
    pub const PARAM_CEILING: ParamId = ParamId(0);
    pub const PARAM_INPUT_DRIVE: ParamId = ParamId(1);
    pub const PARAM_RELEASE: ParamId = ParamId(2);
    pub const PARAM_MIX: ParamId = ParamId(3);
}

impl ChorusPatch {
    pub const PARAM_RATE: ParamId = ParamId(0);
    pub const PARAM_DEPTH: ParamId = ParamId(1);
    pub const PARAM_WIDTH: ParamId = ParamId(2);
    pub const PARAM_MIX: ParamId = ParamId(3);
}

impl DelayPatch {
    pub const PARAM_MODE: ParamId = ParamId(0);
    pub const PARAM_TIME: ParamId = ParamId(1);
    pub const PARAM_FEEDBACK: ParamId = ParamId(2);
    pub const PARAM_MIX: ParamId = ParamId(3);
}

impl ReverbPatch {
    pub const PARAM_SIZE: ParamId = ParamId(0);
    pub const PARAM_DECAY: ParamId = ParamId(1);
    pub const PARAM_DAMPING: ParamId = ParamId(2);
    pub const PARAM_PREDELAY: ParamId = ParamId(3);
    pub const PARAM_WIDTH: ParamId = ParamId(4);
    pub const PARAM_MIX: ParamId = ParamId(5);
}

param_table!(
    EQ_SPECS = [
        (0, F, "HPF", hz(20.0, 600.0), 0.0, Continuous),
        (1, O, "Low", db(-12.0, 12.0, 0.5), 0.5, Continuous),
        (2, M, "Mid", db(-12.0, 12.0, 0.5), 0.5, Continuous),
        (
            3,
            Z,
            "Mid Freq",
            hz(160.0, 6_000.0),
            0.505_631_6,
            Continuous
        ),
        (
            4,
            Q,
            "Mid Q",
            log_scale(0.3, 8.0, ""),
            0.298_722_4,
            Continuous
        ),
        (5, I, "High", db(-12.0, 12.0, 0.5), 0.5, Continuous),
    ]
);
param_table!(
    COMPRESSOR_SPECS = [
        (
            0,
            T,
            "Threshold",
            db(-48.0, 0.0, 0.5),
            34.0 / 48.0,
            Continuous
        ),
        (
            1,
            R,
            "Ratio",
            log_scale(1.0, 20.0, ":1"),
            0.462_756_4,
            Continuous
        ),
        (
            2,
            A,
            "Attack",
            log_scale(0.5, 100.0, "ms"),
            0.523_296_1,
            Continuous
        ),
        (
            3,
            E,
            "Release",
            log_scale(10.0, 1_000.0, "ms"),
            0.539_590_6,
            Continuous
        ),
        (4, M, "Makeup", db(-6.0, 24.0, 0.5), 8.0 / 30.0, Continuous),
        (5, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    LIMITER_SPECS = [
        (
            0,
            C,
            "Ceiling",
            db(-18.0, -0.1, 0.1),
            17.7 / 17.9,
            Continuous
        ),
        (1, D, "In Drive", db(0.0, 24.0, 0.5), 0.0, Continuous),
        (
            2,
            R,
            "Release",
            log_scale(10.0, 1_000.0, "ms"),
            0.451_545,
            Continuous
        ),
        (3, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    CHORUS_SPECS = [
        (0, R, "Rate", hz(0.05, 6.0), 0.500_866_7, Continuous),
        (1, D, "Depth", PCT, 0.45, Continuous),
        (2, W, "Width", PCT, 0.85, Continuous),
        (3, X, "Mix", PCT, 0.40, Continuous),
    ]
);
param_table!(
    DELAY_SPECS = [
        (
            0,
            M,
            "Mode",
            ValueScale::Choice(<DelayMode as ChoiceEnum>::LABELS),
            0.0,
            Continuous
        ),
        (
            1,
            T,
            "Time",
            lin(0.5, 32.0, 0.25, "steps"),
            2.5 / 31.5,
            Continuous
        ),
        (
            2,
            F,
            "Feedback",
            lin(0.0, 0.88, 0.01, ""),
            0.30 / 0.88,
            Continuous
        ),
        (3, X, "Mix", PCT, 1.0, Continuous),
    ]
);
param_table!(
    REVERB_SPECS = [
        (0, S, "Size", PCT, 0.55, Continuous),
        (
            1,
            D,
            "Decay",
            lin(0.2, 12.0, 0.1, "s"),
            2.2 / 11.8,
            Continuous
        ),
        (
            2,
            M,
            "Damping",
            hz(500.0, 18_000.0),
            0.693_426_4,
            Continuous
        ),
        (
            3,
            P,
            "Predelay",
            lin(0.0, 120.0, 1.0, "ms"),
            12.0 / 120.0,
            Continuous
        ),
        (4, W, "Width", PCT, 0.80, Continuous),
        (5, X, "Mix", PCT, 0.25, Continuous),
    ]
);
param_table!(
    BUS_SPECS = [
        (
            0,
            G,
            "Gain",
            ValueScale::DbFader,
            CHANNEL_GAIN_UNITY_NORM,
            Continuous
        ),
        (1, P, "Pan", BIP_PCT, 0.5, Continuous),
        (2, W, "Width", lin(0.0, 2.0, 0.02, "x"), 0.5, Continuous),
        (
            3,
            R,
            "SC Release",
            lin(10.0, 2_000.0, 10.0, "ms"),
            170.0 / 1_990.0,
            Continuous
        ),
        (4, D, "SC Depth", PCT, 0.75, Continuous),
    ]
);

impl_dsp_node_spec!(EqPatch, |_: &Self| "EQ", EQ_SPECS, EqPatch::validate, {
    0 => f32 hpf_hz, 1 => f32 low_db, 2 => f32 mid_db, 3 => f32 mid_hz, 4 => f32 mid_q, 5 => f32 high_db,
});
impl_dsp_node_spec!(CompressorPatch, |_: &Self| "Compressor", COMPRESSOR_SPECS, CompressorPatch::validate, {
    0 => f32 threshold_db, 1 => f32 ratio, 2 => f32 attack_ms, 3 => f32 release_ms, 4 => f32 makeup_db, 5 => f32 mix,
});
impl_dsp_node_spec!(LimiterPatch, |_: &Self| "Limiter", LIMITER_SPECS, LimiterPatch::validate, {
    0 => f32 ceiling_db, 1 => f32 input_drive_db, 2 => f32 release_ms, 3 => f32 mix,
});
impl_dsp_node_spec!(ChorusPatch, |_: &Self| "Chorus", CHORUS_SPECS, ChorusPatch::validate, {
    0 => f32 rate_hz, 1 => f32 depth, 2 => f32 width, 3 => f32 mix,
});
impl_dsp_node_spec!(DelayPatch, |_: &Self| "Delay", DELAY_SPECS, DelayPatch::validate, {
    0 => choice mode(DelayMode), 1 => f32 steps, 2 => f32 feedback, 3 => f32 mix,
});
impl_dsp_node_spec!(ReverbPatch, |_: &Self| "Reverb", REVERB_SPECS, ReverbPatch::validate, {
    0 => f32 size, 1 => f32 decay_seconds, 2 => f32 damping_hz, 3 => f32 predelay_ms, 4 => f32 width, 5 => f32 mix,
});
impl_dsp_node_spec!(BusSpec, |b: &Self| match b.role {
    BusRole::Group => "Group Bus",
    BusRole::Return => "Return Bus",
    BusRole::Master => "Master Bus",
}, BUS_SPECS, |b: &Self| {
    ensure!(
        b.gain.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&b.gain)
            && b.pan.is_finite() && (-1.0..=1.0).contains(&b.pan)
            && b.width.is_finite() && (0.0..=2.0).contains(&b.width)
            && b.duck_release_ms.is_finite() && (10.0..=2_000.0).contains(&b.duck_release_ms)
            && b.duck_depth.is_finite() && (0.0..=1.0).contains(&b.duck_depth),
        "Bus parameters out of bounds: gain={}, pan={}, width={}, duck_release_ms={}, duck_depth={}",
        b.gain,
        b.pan,
        b.width,
        b.duck_release_ms,
        b.duck_depth
    );
    ensure!(
        b.inserts.len() <= MAX_INSERTS,
        "Bus insert chain exceeds MAX_INSERTS ({MAX_INSERTS}), got {}",
        b.inserts.len()
    );
    Ok(())
}, {
    0 => f32 gain, 1 => f32 pan, 2 => f32 width, 3 => f32 duck_release_ms, 4 => f32 duck_depth,
});
