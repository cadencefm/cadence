//! Unified [`SmartWire`] connections, [`WirePayload`] variants, wire parameter specs,
//! and the single parameter evaluation law ([`resolve_effective_param`]).

use crate::graph::ids::{NodeId, ParamId, SafeTag, WireId};
use crate::graph::params::{ParamSpec, UpdatePolicy, ValueScale};
use crate::graph::ports::{InPort, OutPort};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const WIRE_PARAM_AMOUNT: ParamId = ParamId(0);
pub const WIRE_PARAM_MODE: ParamId = ParamId(1);
pub const WIRE_PARAM_CURVE: ParamId = ParamId(2);
pub const WIRE_PARAM_RANGE_MIN: ParamId = ParamId(3);
pub const WIRE_PARAM_RANGE_MAX: ParamId = ParamId(4);

/// Minimum and maximum native attenuverter `amount` on a [`WirePayload::Signal`] wire,
/// spanning `±4.0` so `scale_wire_to_cable_amount` covers the full `cable_amount_range`
/// across `PitchCv` (`±48 st`), `Filter.Cv` (`±6 oct`), `FmIn` (`±1.0`), and `PwCv` (`±0.45`).
pub const WIRE_AMOUNT_MIN: f32 = -4.0;
pub const WIRE_AMOUNT_MAX: f32 = 4.0;
pub const WIRE_AMOUNT_DEFAULT_NORM: f32 = 0.625;

/// Modulation combination operator on a [`WirePayload::Signal`] edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineMode {
    Set,
    #[default]
    Add,
    Mul,
}

impl CombineMode {
    pub const fn to_index(self) -> usize {
        match self {
            Self::Set => 0,
            Self::Add => 1,
            Self::Mul => 2,
        }
    }

    pub const fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Set,
            2 => Self::Mul,
            _ => Self::Add,
        }
    }
}

/// Transfer response curve applied to incoming modulation signals before `amount` scaling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireCurve {
    #[default]
    Linear,
    Exp,
    #[serde(rename = "s_curve")]
    SCurve,
}

impl WireCurve {
    pub const fn to_index(self) -> usize {
        match self {
            Self::Linear => 0,
            Self::Exp => 1,
            Self::SCurve => 2,
        }
    }

    pub const fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::Exp,
            2 => Self::SCurve,
            _ => Self::Linear,
        }
    }

    /// Shape a normalized unipolar `[0, 1]` or bipolar `[-1, 1]` signal symmetrically.
    #[inline]
    pub fn eval(self, signal: f32) -> f32 {
        if !signal.is_finite() {
            return 0.0;
        }
        let s = signal.clamp(-1.0, 1.0);
        match self {
            Self::Linear => s,
            Self::Exp => s * s.abs(),
            Self::SCurve => {
                let t = s.abs();
                s.signum() * t * t * (3.0 - 2.0 * t)
            }
        }
    }
}

/// Conditional roadmap rule on a `Section.Out -> Section.ScoreIn` wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScoreTransition {
    #[default]
    Next,
    VoltaPass {
        pass: u8,
    },
    LoopBack {
        repeats: u8,
    },
}

/// Score roadmap transition payload with optional anacrusis `pickup_steps`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreEdge {
    #[serde(default)]
    pub transition: ScoreTransition,
    #[serde(default)]
    pub pickup_steps: i8,
}

impl ScoreEdge {
    #[inline]
    pub const fn next() -> Self {
        Self {
            transition: ScoreTransition::Next,
            pickup_steps: 0,
        }
    }

    #[inline]
    pub const fn volta(pass: u8) -> Self {
        Self {
            transition: ScoreTransition::VoltaPass { pass },
            pickup_steps: 0,
        }
    }

    #[inline]
    pub const fn loop_back(repeats: u8) -> Self {
        Self {
            transition: ScoreTransition::LoopBack { repeats },
            pickup_steps: 0,
        }
    }

    #[inline]
    pub const fn with_pickup(mut self, pickup_steps: i8) -> Self {
        self.pickup_steps = pickup_steps;
        self
    }

    pub fn validate(self) -> Result<()> {
        match self.transition {
            ScoreTransition::Next => {}
            ScoreTransition::VoltaPass { pass } => {
                ensure!(
                    (1..=32).contains(&pass),
                    "VoltaPass pass must be 1..=32, got {pass}"
                );
            }
            ScoreTransition::LoopBack { repeats } => {
                ensure!(
                    (1..=64).contains(&repeats),
                    "LoopBack repeats must be 1..=64, got {repeats}"
                );
            }
        }
        ensure!(
            (-64..=64).contains(&self.pickup_steps),
            "ScoreEdge pickup_steps must be within -64..=64"
        );
        Ok(())
    }
}

/// Domain payload carried by a [`SmartWire`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WirePayload {
    Signal {
        #[serde(default)]
        mode: CombineMode,
        amount: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<(f32, f32)>,
        #[serde(default)]
        curve: WireCurve,
    },
    Score(ScoreEdge),
    Activate,
}

impl WirePayload {
    #[inline]
    pub const fn signal_default() -> Self {
        Self::Signal {
            mode: CombineMode::Add,
            amount: 1.0,
            range: None,
            curve: WireCurve::Linear,
        }
    }

    pub fn validate(&self) -> Result<()> {
        match *self {
            Self::Signal { amount, range, .. } => {
                ensure!(
                    amount.is_finite() && (WIRE_AMOUNT_MIN..=WIRE_AMOUNT_MAX).contains(&amount),
                    "Signal wire amount must be finite and within {WIRE_AMOUNT_MIN}..={WIRE_AMOUNT_MAX}, got {amount}"
                );
                if let Some((lo, hi)) = range {
                    ensure!(
                        lo.is_finite()
                            && hi.is_finite()
                            && (0.0..=1.0).contains(&lo)
                            && (0.0..=1.0).contains(&hi)
                            && lo <= hi,
                        "Signal wire range ({lo}, {hi}) must satisfy 0.0 <= lo <= hi <= 1.0"
                    );
                }
                Ok(())
            }
            Self::Score(edge) => edge.validate(),
            Self::Activate => Ok(()),
        }
    }
}

/// Directed edge in a [`crate::graph::ProjectGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartWire {
    pub id: WireId,
    pub from: (NodeId, OutPort),
    pub to: (NodeId, InPort),
    pub payload: WirePayload,
    #[serde(default)]
    pub muted: bool,
}

const WIRE_SIGNAL_SPECS: &[ParamSpec] = &[
    ParamSpec::new(
        0,
        SafeTag::A,
        "Amount",
        ValueScale::Linear {
            min: WIRE_AMOUNT_MIN,
            max: WIRE_AMOUNT_MAX,
            step: 0.05,
            unit: "",
        },
        WIRE_AMOUNT_DEFAULT_NORM,
        UpdatePolicy::Continuous,
    ),
    ParamSpec::new(
        1,
        SafeTag::M,
        "Mode",
        ValueScale::Choice(&["Set", "Add", "Mul"]),
        0.5,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        2,
        SafeTag::C,
        "Curve",
        ValueScale::Choice(&["Linear", "Exp", "SCurve"]),
        0.0,
        UpdatePolicy::Continuous,
    ),
    ParamSpec::new(
        3,
        SafeTag::R,
        "Range Min",
        ValueScale::Percent { bipolar: false },
        0.0,
        UpdatePolicy::Continuous,
    ),
    ParamSpec::new(
        4,
        SafeTag::E,
        "Range Max",
        ValueScale::Percent { bipolar: false },
        1.0,
        UpdatePolicy::Continuous,
    ),
];

/// Authoritative [`ParamSpec`] table for [`WirePayload::Signal`] smart wires.
#[inline]
pub const fn wire_param_specs() -> &'static [ParamSpec] {
    WIRE_SIGNAL_SPECS
}

impl SmartWire {
    pub fn param_specs(&self) -> &'static [ParamSpec] {
        match self.payload {
            WirePayload::Signal { .. } => WIRE_SIGNAL_SPECS,
            WirePayload::Score(_) | WirePayload::Activate => &[],
        }
    }

    #[inline]
    pub fn param_spec(&self, id: ParamId) -> Option<&'static ParamSpec> {
        let specs = self.param_specs();
        specs.get(usize::from(id.0)).filter(|s| s.id == id)
    }

    pub fn read_param_norm(&self, id: ParamId) -> Option<f32> {
        let spec = self.param_spec(id)?;
        let WirePayload::Signal {
            mode,
            amount,
            range,
            curve,
        } = self.payload
        else {
            return None;
        };
        let (rmin, rmax) = range.unwrap_or((0.0, 1.0));
        let native = match id.0 {
            0 => amount,
            1 => mode.to_index() as f32,
            2 => curve.to_index() as f32,
            3 => rmin,
            4 => rmax,
            _ => return None,
        };
        Some(spec.normalize(native))
    }

    pub fn write_param_norm(&mut self, id: ParamId, norm: f32) -> bool {
        let Some(spec) = self.param_spec(id) else {
            return false;
        };
        let v = spec.denormalize(norm);
        let WirePayload::Signal {
            mode,
            amount,
            range,
            curve,
        } = &mut self.payload
        else {
            return false;
        };
        match id.0 {
            0 => *amount = v.clamp(WIRE_AMOUNT_MIN, WIRE_AMOUNT_MAX),
            1 => *mode = CombineMode::from_index(v.round().max(0.0) as usize),
            2 => *curve = WireCurve::from_index(v.round().max(0.0) as usize),
            3 => {
                let (_, cur_hi) = range.unwrap_or((0.0, 1.0));
                let lo = v.clamp(0.0, 1.0);
                let hi = cur_hi.max(lo);
                *range = if lo <= 1e-6 && hi >= 1.0 - 1e-6 {
                    None
                } else {
                    Some((lo, hi))
                };
            }
            4 => {
                let (cur_lo, _) = range.unwrap_or((0.0, 1.0));
                let hi = v.clamp(0.0, 1.0);
                let lo = cur_lo.min(hi);
                *range = if lo <= 1e-6 && hi >= 1.0 - 1e-6 {
                    None
                } else {
                    Some((lo, hi))
                };
            }
            _ => return false,
        }
        true
    }
}

/// Pre-resolved incoming `Control` modulation input for [`resolve_effective_param`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IncomingControlWire {
    pub wire_id: WireId,
    pub signal: f32,
    pub mode: CombineMode,
    pub amount: f32,
    pub range: Option<(f32, f32)>,
    pub curve: WireCurve,
}

#[inline]
fn apply_control_step(v: f32, w: &IncomingControlWire) -> f32 {
    let (lo, hi) = match w.range {
        Some((a, b)) => {
            let a = if a.is_finite() {
                a.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let b = if b.is_finite() {
                b.clamp(0.0, 1.0)
            } else {
                1.0
            };
            (a.min(b), a.max(b))
        }
        None => (0.0, 1.0),
    };
    let amt = if w.amount.is_finite() {
        w.amount.clamp(WIRE_AMOUNT_MIN, WIRE_AMOUNT_MAX)
    } else {
        0.0
    };
    let shaped = w.curve.eval(w.signal) * amt;
    match w.mode {
        CombineMode::Set => {
            if amt < 0.0 {
                let t = (-shaped).clamp(0.0, 1.0);
                (hi - t * (hi - lo)).clamp(lo, hi)
            } else {
                let t = shaped.clamp(0.0, 1.0);
                (lo + t * (hi - lo)).clamp(lo, hi)
            }
        }
        CombineMode::Add => (v + shaped).clamp(lo, hi),
        CombineMode::Mul => (v * (1.0 + shaped)).clamp(lo, hi),
    }
}

/// Single Parameter Evaluation Law (`Base -> Section Pin -> LiveValue -> ordered SmartWires`).
///
/// Shared identically by `cadence-core::eval` (audio compilation) and `cadence-app::view`
/// (live UI rings/meters). Incoming `Control` wires are applied deterministically in
/// ascending [`WireId`] order.
pub fn resolve_effective_param(
    base_norm: f32,
    section_pin: Option<f32>,
    live_value: Option<f32>,
    incoming_wires: &[IncomingControlWire],
) -> f32 {
    let raw_base = live_value.or(section_pin).unwrap_or(base_norm);
    let mut v = if raw_base.is_finite() {
        raw_base.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if incoming_wires.is_empty() {
        return v;
    }

    // Fast zero-allocation path when wires are already sorted by WireId (e.g. from BTreeMap).
    if incoming_wires
        .windows(2)
        .all(|pair| pair[0].wire_id <= pair[1].wire_id)
    {
        for w in incoming_wires {
            v = apply_control_step(v, w);
        }
        return v.clamp(0.0, 1.0);
    }

    let mut sorted = incoming_wires.to_vec();
    sorted.sort_by_key(|w| w.wire_id);
    for w in &sorted {
        v = apply_control_step(v, w);
    }
    v.clamp(0.0, 1.0)
}
