//! Unified [`SmartWire`] connections, [`WirePayload`] variants, wire parameter specs,
//! and the single parameter evaluation law ([`resolve_effective_param`]).

use crate::graph::groups::MAX_CHOKE_GROUPS;
use crate::graph::ids::{NodeId, ParamId, SafeTag, WireId};
use crate::graph::nodes::{
    SECTION_PHASE_MAX, SECTION_PHASE_MIN, SECTION_TRANSPOSE_MAX, SECTION_TRANSPOSE_MIN,
};
use crate::graph::params::{ChoiceEnum, ParamSpec, UpdatePolicy, ValueScale};
use crate::graph::ports::{InPort, OutPort};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const WIRE_PARAM_AMOUNT: ParamId = ParamId(0);
pub const WIRE_PARAM_MODE: ParamId = ParamId(1);
pub const WIRE_PARAM_CURVE: ParamId = ParamId(2);
pub const WIRE_PARAM_RANGE_MIN: ParamId = ParamId(3);
pub const WIRE_PARAM_RANGE_MAX: ParamId = ParamId(4);

pub const EVENT_PARAM_LOW_MIDI: ParamId = ParamId(0);
pub const EVENT_PARAM_HIGH_MIDI: ParamId = ParamId(1);
pub const EVENT_PARAM_LOW_VEL: ParamId = ParamId(2);
pub const EVENT_PARAM_HIGH_VEL: ParamId = ParamId(3);
pub const EVENT_PARAM_CHOKE_GROUP: ParamId = ParamId(4);
pub const EVENT_PARAM_TRANSPOSE: ParamId = ParamId(5);

pub const SCORE_PARAM_TRANSITION: ParamId = ParamId(0);
pub const SCORE_PARAM_COUNT: ParamId = ParamId(1);
pub const SCORE_PARAM_PICKUP: ParamId = ParamId(2);

pub const ACTIVATE_PARAM_WIN_START: ParamId = ParamId(0);
pub const ACTIVATE_PARAM_WIN_END: ParamId = ParamId(1);
pub const ACTIVATE_PARAM_PHASE: ParamId = ParamId(2);
pub const ACTIVATE_PARAM_TRANSPOSE: ParamId = ParamId(3);
pub const ACTIVATE_PARAM_PASS: ParamId = ParamId(4);
pub const ACTIVATE_PARAM_SUPPRESS: ParamId = ParamId(5);

pub const ACTIVATE_MAX_WINDOW_STEPS: u16 = 256;
pub const ACTIVATE_MAX_PASS: u8 = 32;

pub const EVENT_ROUTE_TRANSPOSE_MIN: i8 = -48;
pub const EVENT_ROUTE_TRANSPOSE_MAX: i8 = 48;

/// Minimum and maximum native attenuverter `amount` on a [`WirePayload::Signal`] wire,
/// spanning `±4.0` so `scale_wire_to_cable_amount` covers the full `cable_amount_range`
/// across `PitchCv` (`±48 st`), `Filter.Cv` (`±6 oct`), `FmIn` (`±1.0`), and `PwCv` (`±0.45`).
pub const WIRE_AMOUNT_MIN: f32 = -4.0;
pub const WIRE_AMOUNT_MAX: f32 = 4.0;
pub const WIRE_AMOUNT_DEFAULT_NORM: f32 = 0.625;

crate::define_choice_enum! {
    /// Modulation combination operator on a [`WirePayload::Signal`] edge.
    #[derive(Default)]
    pub enum CombineMode [array] {
        Set => ("set", "Set", ["0", "="]),
        #[default]
        Add => ("add", "Add", ["1", "+"]),
        Mul => ("mul", "Mul", ["2", "*", "scale"]),
    }
}

crate::define_choice_enum! {
    /// Transfer response curve applied to incoming modulation signals before `amount` scaling.
    #[derive(Default)]
    pub enum WireCurve [array] {
        #[default]
        Linear => ("linear", "Linear", ["0", "lin"]),
        Exp => ("exp", "Exp", ["1", "exponential"]),
        #[serde(rename = "s_curve")]
        SCurve => ("s_curve", "SCurve", ["2", "scurve", "smooth"]),
    }
}

impl WireCurve {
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
    DalSegno,
    DaCapo,
    ToCoda,
    Fine,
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
    pub const fn dal_segno() -> Self {
        Self {
            transition: ScoreTransition::DalSegno,
            pickup_steps: 0,
        }
    }

    #[inline]
    pub const fn da_capo() -> Self {
        Self {
            transition: ScoreTransition::DaCapo,
            pickup_steps: 0,
        }
    }

    #[inline]
    pub const fn to_coda() -> Self {
        Self {
            transition: ScoreTransition::ToCoda,
            pickup_steps: 0,
        }
    }

    #[inline]
    pub const fn fine() -> Self {
        Self {
            transition: ScoreTransition::Fine,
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
            ScoreTransition::Next
            | ScoreTransition::DalSegno
            | ScoreTransition::DaCapo
            | ScoreTransition::ToCoda
            | ScoreTransition::Fine => {}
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

fn default_high_midi() -> u8 {
    127
}

fn default_one() -> f32 {
    1.0
}

/// Key/velocity/choke routing filter carried on [`WirePayload::Events`] cables
/// (such as outgoing `NodeBody::Split` zone routes).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRoute {
    #[serde(default)]
    pub low_midi: u8,
    #[serde(default = "default_high_midi")]
    pub high_midi: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_override: Option<u8>,
    #[serde(default)]
    pub low_vel: f32,
    #[serde(default = "default_one")]
    pub high_vel: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choke_group: Option<u8>,
    #[serde(default)]
    pub transpose: i8,
}

impl Default for EventRoute {
    #[inline]
    fn default() -> Self {
        Self::pass_through()
    }
}

/// Shared half-open `[low_vel, high_vel)` velocity window check (inclusive at `high_vel == 1.0`,
/// point-match when `high_vel == low_vel`) used by both [`EventRoute`] and [`crate::rack::RackZone`].
#[inline]
pub fn velocity_in_range(velocity: f32, low_vel: f32, high_vel: f32) -> bool {
    if !velocity.is_finite() {
        return false;
    }
    let v = velocity.clamp(0.0, 1.0);
    if (high_vel - low_vel).abs() <= 1e-6 {
        return (v - low_vel).abs() <= 1e-5;
    }
    let above_low = v >= low_vel;
    let below_high = if high_vel >= 1.0 - 1e-5 {
        v <= 1.0
    } else {
        v < high_vel
    };
    above_low && below_high
}

impl EventRoute {
    /// Full-range pass-through event route (`0..=127`, `0.0..=1.0`, no choke, `0 st`).
    #[inline]
    pub const fn pass_through() -> Self {
        Self {
            low_midi: 0,
            high_midi: 127,
            root_override: None,
            low_vel: 0.0,
            high_vel: 1.0,
            choke_group: None,
            transpose: 0,
        }
    }

    /// Single-key drum/percussion pad route (`midi..=midi`, full velocity).
    #[inline]
    pub const fn single_pad(midi: u8) -> Self {
        let m = if midi > 127 { 127 } else { midi };
        Self {
            low_midi: m,
            high_midi: m,
            root_override: None,
            low_vel: 0.0,
            high_vel: 1.0,
            choke_group: None,
            transpose: 0,
        }
    }

    /// Key-range zone route (`low..=high`, full velocity).
    #[inline]
    pub const fn key_range(low: u8, high: u8) -> Self {
        let lo = if low > 127 { 127 } else { low };
        let hi = if high > 127 { 127 } else { high };
        let (a, b) = if lo <= hi { (lo, hi) } else { (hi, lo) };
        Self {
            low_midi: a,
            high_midi: b,
            root_override: None,
            low_vel: 0.0,
            high_vel: 1.0,
            choke_group: None,
            transpose: 0,
        }
    }

    #[inline]
    pub const fn with_vel_range(mut self, low_vel: f32, high_vel: f32) -> Self {
        self.low_vel = low_vel;
        self.high_vel = high_vel;
        self
    }

    #[inline]
    pub const fn with_choke_group(mut self, choke_group: Option<u8>) -> Self {
        self.choke_group = choke_group;
        self
    }

    #[inline]
    pub const fn with_transpose(mut self, transpose: i8) -> Self {
        self.transpose = transpose;
        self
    }

    #[inline]
    pub const fn with_root_override(mut self, root_override: Option<u8>) -> Self {
        self.root_override = root_override;
        self
    }

    /// Return true when `(midi, velocity)` satisfies this route's key and velocity windows
    /// (half-open `[low_vel, high_vel)` except inclusive `1.0` at `high_vel == 1.0`,
    /// matching [`crate::rack::RackZone::matches`]).
    #[inline]
    pub fn matches(self, midi: u8, velocity: f32) -> bool {
        if !velocity.is_finite() || midi < self.low_midi || midi > self.high_midi {
            return false;
        }
        self.matches_velocity(velocity)
    }

    #[inline]
    pub fn matches_velocity(self, velocity: f32) -> bool {
        velocity_in_range(velocity, self.low_vel, self.high_vel)
    }

    /// Apply `root_override` (if present) and `transpose`, clamping to `0..=127`.
    #[inline]
    pub fn apply_pitch(self, midi: u8) -> u8 {
        let base = self.root_override.unwrap_or(midi).min(127);
        (i16::from(base) + i16::from(self.transpose)).clamp(0, 127) as u8
    }

    /// Whether this route passes all MIDI keys `0..=127` unfiltered.
    #[inline]
    pub const fn is_full_key_range(self) -> bool {
        self.low_midi == 0 && self.high_midi == 127
    }

    pub fn validate(self) -> Result<()> {
        ensure!(
            self.low_midi <= self.high_midi && self.high_midi <= 127,
            "EventRoute MIDI bounds must satisfy 0 <= low_midi <= high_midi <= 127, got {}..={}",
            self.low_midi,
            self.high_midi
        );
        if let Some(root) = self.root_override {
            ensure!(
                root <= 127,
                "EventRoute root_override must be 0..=127, got {root}"
            );
        }
        ensure!(
            self.low_vel.is_finite()
                && self.high_vel.is_finite()
                && 0.0 <= self.low_vel
                && self.low_vel <= self.high_vel
                && self.high_vel <= 1.0,
            "EventRoute velocity bounds must satisfy 0.0 <= low_vel <= high_vel <= 1.0, got {}..={}",
            self.low_vel,
            self.high_vel
        );
        if let Some(cg) = self.choke_group {
            ensure!(
                (1..=MAX_CHOKE_GROUPS).contains(&cg),
                "EventRoute choke_group must be 1..={MAX_CHOKE_GROUPS}, got {cg}"
            );
        }
        ensure!(
            (EVENT_ROUTE_TRANSPOSE_MIN..=EVENT_ROUTE_TRANSPOSE_MAX).contains(&self.transpose),
            "EventRoute transpose must be {EVENT_ROUTE_TRANSPOSE_MIN}..={EVENT_ROUTE_TRANSPOSE_MAX}, got {}",
            self.transpose
        );
        Ok(())
    }
}

/// Section-to-Material activation payload carried on `Section.Activate -> Node.ScoreActivate` wires.
///
/// Unifies full-section activations, sub-section bar/step windows (`window`), local step phase shifts,
/// semitone transpositions, pass-scoped overrides (`pass`), and inherited-activation suppressions
/// (`suppress`) onto a single first-class [`SmartWire`] representation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationSpec {
    /// Optional section-local half-open active window `[start_step, end_step)`. `None` = full section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<(u16, u16)>,
    /// Section-local step phase shift (`-64..=+64`).
    #[serde(default)]
    pub phase_offset_steps: i16,
    /// Section-local chromatic transposition in semitones (`-24..=+24`).
    #[serde(default)]
    pub transpose_semitones: i8,
    /// Optional 1-based pass filter (`Some(2)` applies strictly on the 2nd visit of this section).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<u8>,
    /// When `true`, suppresses an activation inherited from `base_section` (or baseline pass).
    #[serde(default)]
    pub suppress: bool,
}

impl ActivationSpec {
    #[inline]
    pub const fn full() -> Self {
        Self {
            window: None,
            phase_offset_steps: 0,
            transpose_semitones: 0,
            pass: None,
            suppress: false,
        }
    }

    #[inline]
    pub const fn suppressed() -> Self {
        Self {
            window: None,
            phase_offset_steps: 0,
            transpose_semitones: 0,
            pass: None,
            suppress: true,
        }
    }

    #[inline]
    pub const fn with_window(mut self, start_step: u16, end_step: u16) -> Self {
        self.window = Some((start_step, end_step));
        self
    }

    #[inline]
    pub const fn with_phase(mut self, steps: i16) -> Self {
        self.phase_offset_steps = steps;
        self
    }

    #[inline]
    pub const fn with_transpose(mut self, semitones: i8) -> Self {
        self.transpose_semitones = semitones;
        self
    }

    #[inline]
    pub const fn with_pass(mut self, pass: u8) -> Self {
        self.pass = Some(pass);
        self
    }

    #[inline]
    pub const fn with_suppress(mut self, suppress: bool) -> Self {
        self.suppress = suppress;
        self
    }

    pub fn validate(self) -> Result<()> {
        if let Some((start, end)) = self.window {
            ensure!(
                start < end,
                "Activation window ({start}..{end}) requires start_step < end_step"
            );
        }
        ensure!(
            (SECTION_PHASE_MIN..=SECTION_PHASE_MAX).contains(&self.phase_offset_steps),
            "Activation phase_offset_steps must be within {SECTION_PHASE_MIN}..={SECTION_PHASE_MAX}, got {}",
            self.phase_offset_steps
        );
        ensure!(
            (SECTION_TRANSPOSE_MIN..=SECTION_TRANSPOSE_MAX).contains(&self.transpose_semitones),
            "Activation transpose_semitones must be within {SECTION_TRANSPOSE_MIN}..={SECTION_TRANSPOSE_MAX}, got {}",
            self.transpose_semitones
        );
        if let Some(pass) = self.pass {
            ensure!(
                (1..=ACTIVATE_MAX_PASS).contains(&pass),
                "Activation pass must be 1..={ACTIVATE_MAX_PASS}, got {pass}"
            );
        }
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
    Events(EventRoute),
    Score(ScoreEdge),
    Activate(#[serde(default)] ActivationSpec),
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

    #[inline]
    pub const fn events_default() -> Self {
        Self::Events(EventRoute::pass_through())
    }

    #[inline]
    pub const fn activate_default() -> Self {
        Self::Activate(ActivationSpec::full())
    }

    #[inline]
    pub const fn activate(spec: ActivationSpec) -> Self {
        Self::Activate(spec)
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
            Self::Events(route) => route.validate(),
            Self::Score(edge) => edge.validate(),
            Self::Activate(spec) => spec.validate(),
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
    /// When `true` on an audio send wire targeting a `Return` bus, tap pre-fader (post-inserts, pre-gain).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pre_fader: bool,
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
        ValueScale::Choice(<CombineMode as ChoiceEnum>::LABELS),
        0.5,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        2,
        SafeTag::C,
        "Curve",
        ValueScale::Choice(<WireCurve as ChoiceEnum>::LABELS),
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

const WIRE_EVENTS_SPECS: &[ParamSpec] = &[
    ParamSpec::new(
        0,
        SafeTag::O,
        "Low MIDI",
        ValueScale::Linear {
            min: 0.0,
            max: 127.0,
            step: 1.0,
            unit: "",
        },
        0.0,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        1,
        SafeTag::I,
        "High MIDI",
        ValueScale::Linear {
            min: 0.0,
            max: 127.0,
            step: 1.0,
            unit: "",
        },
        1.0,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        2,
        SafeTag::V,
        "Low Vel",
        ValueScale::Percent { bipolar: false },
        0.0,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        3,
        SafeTag::E,
        "High Vel",
        ValueScale::Percent { bipolar: false },
        1.0,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        4,
        SafeTag::C,
        "Choke Group",
        ValueScale::Choice(&["Off", "1", "2", "3", "4", "5", "6", "7", "8"]),
        0.0,
        UpdatePolicy::OnTrigger,
    ),
    ParamSpec::new(
        5,
        SafeTag::T,
        "Transpose",
        ValueScale::Semitones {
            min: EVENT_ROUTE_TRANSPOSE_MIN as i16,
            max: EVENT_ROUTE_TRANSPOSE_MAX as i16,
        },
        0.5,
        UpdatePolicy::OnTrigger,
    ),
];

const WIRE_SCORE_SPECS: &[ParamSpec] = &[
    ParamSpec::new(
        0,
        SafeTag::M,
        "Transition",
        ValueScale::Choice(&[
            "Next",
            "LoopBack",
            "VoltaPass",
            "DalSegno",
            "DaCapo",
            "ToCoda",
            "Fine",
        ]),
        0.0,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        1,
        SafeTag::C,
        "Count",
        ValueScale::Linear {
            min: 1.0,
            max: 64.0,
            step: 1.0,
            unit: "x",
        },
        0.0,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        2,
        SafeTag::P,
        "Pickup",
        ValueScale::Linear {
            min: -64.0,
            max: 64.0,
            step: 1.0,
            unit: "steps",
        },
        0.5,
        UpdatePolicy::Structural,
    ),
];

const WIRE_ACTIVATE_SPECS: &[ParamSpec] = &[
    ParamSpec::new(
        0,
        SafeTag::S,
        "Win Start",
        ValueScale::Linear {
            min: 0.0,
            max: ACTIVATE_MAX_WINDOW_STEPS as f32,
            step: 1.0,
            unit: "steps",
        },
        0.0,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        1,
        SafeTag::E,
        "Win End",
        ValueScale::Linear {
            min: 0.0,
            max: ACTIVATE_MAX_WINDOW_STEPS as f32,
            step: 1.0,
            unit: "steps",
        },
        0.0,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        2,
        SafeTag::P,
        "Phase",
        ValueScale::Linear {
            min: SECTION_PHASE_MIN as f32,
            max: SECTION_PHASE_MAX as f32,
            step: 1.0,
            unit: "steps",
        },
        0.5,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        3,
        SafeTag::T,
        "Transpose",
        ValueScale::Semitones {
            min: SECTION_TRANSPOSE_MIN as i16,
            max: SECTION_TRANSPOSE_MAX as i16,
        },
        0.5,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        4,
        SafeTag::N,
        "Pass",
        ValueScale::Choice(&["All", "1", "2", "3", "4", "5", "6", "7", "8"]),
        0.0,
        UpdatePolicy::Structural,
    ),
    ParamSpec::new(
        5,
        SafeTag::U,
        "State",
        ValueScale::Choice(&["Active", "Suppress"]),
        0.0,
        UpdatePolicy::Structural,
    ),
];

/// Authoritative [`ParamSpec`] table for [`WirePayload::Signal`] smart wires.
#[inline]
pub const fn wire_param_specs() -> &'static [ParamSpec] {
    WIRE_SIGNAL_SPECS
}

/// Authoritative [`ParamSpec`] table for [`WirePayload::Events`] zone-routing wires.
#[inline]
pub const fn event_wire_param_specs() -> &'static [ParamSpec] {
    WIRE_EVENTS_SPECS
}

/// Authoritative [`ParamSpec`] table for [`WirePayload::Score`] roadmap transition wires.
#[inline]
pub const fn score_wire_param_specs() -> &'static [ParamSpec] {
    WIRE_SCORE_SPECS
}

/// Authoritative [`ParamSpec`] table for [`WirePayload::Activate`] section orchestration wires.
#[inline]
pub const fn activate_wire_param_specs() -> &'static [ParamSpec] {
    WIRE_ACTIVATE_SPECS
}

impl SmartWire {
    pub fn param_specs(&self) -> &'static [ParamSpec] {
        match self.payload {
            WirePayload::Signal { .. } => WIRE_SIGNAL_SPECS,
            WirePayload::Events(_) => WIRE_EVENTS_SPECS,
            WirePayload::Score(_) => WIRE_SCORE_SPECS,
            WirePayload::Activate(_) => WIRE_ACTIVATE_SPECS,
        }
    }

    #[inline]
    pub fn param_spec(&self, id: ParamId) -> Option<&'static ParamSpec> {
        let specs = self.param_specs();
        specs.get(usize::from(id.0)).filter(|s| s.id == id)
    }

    pub fn read_param_norm(&self, id: ParamId) -> Option<f32> {
        let spec = self.param_spec(id)?;
        let native = match self.payload {
            WirePayload::Signal {
                mode,
                amount,
                range,
                curve,
            } => {
                let (rmin, rmax) = range.unwrap_or((0.0, 1.0));
                match id.0 {
                    0 => amount,
                    1 => mode.to_index() as f32,
                    2 => curve.to_index() as f32,
                    3 => rmin,
                    4 => rmax,
                    _ => return None,
                }
            }
            WirePayload::Events(route) => match id.0 {
                0 => f32::from(route.low_midi),
                1 => f32::from(route.high_midi),
                2 => route.low_vel,
                3 => route.high_vel,
                4 => f32::from(route.choke_group.unwrap_or(0)),
                5 => f32::from(route.transpose),
                _ => return None,
            },
            WirePayload::Score(edge) => match id.0 {
                0 => match edge.transition {
                    ScoreTransition::Next => 0.0,
                    ScoreTransition::LoopBack { .. } => 1.0,
                    ScoreTransition::VoltaPass { .. } => 2.0,
                    ScoreTransition::DalSegno => 3.0,
                    ScoreTransition::DaCapo => 4.0,
                    ScoreTransition::ToCoda => 5.0,
                    ScoreTransition::Fine => 6.0,
                },
                1 => match edge.transition {
                    ScoreTransition::LoopBack { repeats } => f32::from(repeats),
                    ScoreTransition::VoltaPass { pass } => f32::from(pass),
                    ScoreTransition::Next
                    | ScoreTransition::DalSegno
                    | ScoreTransition::DaCapo
                    | ScoreTransition::ToCoda
                    | ScoreTransition::Fine => 1.0,
                },
                2 => f32::from(edge.pickup_steps),
                _ => return None,
            },
            WirePayload::Activate(act) => match id.0 {
                0 => f32::from(act.window.map_or(0, |(s, _)| s)),
                1 => f32::from(act.window.map_or(0, |(_, e)| e)),
                2 => f32::from(act.phase_offset_steps),
                3 => f32::from(act.transpose_semitones),
                4 => f32::from(act.pass.unwrap_or(0).min(8)),
                5 => {
                    if act.suppress {
                        1.0
                    } else {
                        0.0
                    }
                }
                _ => return None,
            },
        };
        Some(spec.normalize(native))
    }

    pub fn write_param_norm(&mut self, id: ParamId, norm: f32) -> bool {
        let Some(spec) = self.param_spec(id) else {
            return false;
        };
        let v = spec.denormalize(norm);
        match &mut self.payload {
            WirePayload::Signal {
                mode,
                amount,
                range,
                curve,
            } => match id.0 {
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
            },
            WirePayload::Events(route) => match id.0 {
                0 => {
                    route.low_midi = v.round().clamp(0.0, 127.0) as u8;
                    if route.high_midi < route.low_midi {
                        route.high_midi = route.low_midi;
                    }
                }
                1 => {
                    route.high_midi = v.round().clamp(0.0, 127.0) as u8;
                    if route.low_midi > route.high_midi {
                        route.low_midi = route.high_midi;
                    }
                }
                2 => {
                    route.low_vel = v.clamp(0.0, 1.0);
                    if route.high_vel < route.low_vel {
                        route.high_vel = route.low_vel;
                    }
                }
                3 => {
                    route.high_vel = v.clamp(0.0, 1.0);
                    if route.low_vel > route.high_vel {
                        route.low_vel = route.high_vel;
                    }
                }
                4 => {
                    let idx = v.round().clamp(0.0, f32::from(MAX_CHOKE_GROUPS)) as u8;
                    route.choke_group = (idx > 0).then_some(idx);
                }
                5 => {
                    route.transpose = v.round().clamp(
                        f32::from(EVENT_ROUTE_TRANSPOSE_MIN),
                        f32::from(EVENT_ROUTE_TRANSPOSE_MAX),
                    ) as i8;
                }
                _ => return false,
            },
            WirePayload::Score(edge) => match id.0 {
                0 => {
                    let idx = v.round().max(0.0) as usize;
                    edge.transition = match idx {
                        1 => {
                            let repeats = match edge.transition {
                                ScoreTransition::LoopBack { repeats } => repeats,
                                ScoreTransition::VoltaPass { pass } => pass.clamp(1, 64),
                                _ => 2,
                            };
                            ScoreTransition::LoopBack { repeats }
                        }
                        2 => {
                            let pass = match edge.transition {
                                ScoreTransition::VoltaPass { pass } => pass,
                                ScoreTransition::LoopBack { repeats } => repeats.clamp(1, 32),
                                _ => 1,
                            };
                            ScoreTransition::VoltaPass { pass }
                        }
                        3 => ScoreTransition::DalSegno,
                        4 => ScoreTransition::DaCapo,
                        5 => ScoreTransition::ToCoda,
                        6 => ScoreTransition::Fine,
                        _ => ScoreTransition::Next,
                    };
                }
                1 => {
                    let count = v.round().clamp(1.0, 64.0) as u8;
                    match &mut edge.transition {
                        ScoreTransition::LoopBack { repeats } => *repeats = count,
                        ScoreTransition::VoltaPass { pass } => *pass = count.clamp(1, 32),
                        ScoreTransition::Next => {
                            if count > 1 {
                                edge.transition = ScoreTransition::LoopBack { repeats: count };
                            }
                        }
                        ScoreTransition::DalSegno
                        | ScoreTransition::DaCapo
                        | ScoreTransition::ToCoda
                        | ScoreTransition::Fine => {}
                    }
                }
                2 => {
                    edge.pickup_steps = v.round().clamp(-64.0, 64.0) as i8;
                }
                _ => return false,
            },
            WirePayload::Activate(act) => match id.0 {
                0 => {
                    let start = v
                        .round()
                        .clamp(0.0, f32::from(ACTIVATE_MAX_WINDOW_STEPS - 1))
                        as u16;
                    match act.window {
                        Some((_, end)) => {
                            if start == 0 && end == 0 {
                                act.window = None;
                            } else {
                                let clamped_end = end.max(start.saturating_add(1));
                                act.window = Some((start, clamped_end));
                            }
                        }
                        None => {
                            if start > 0 {
                                let end = start
                                    .saturating_add(16)
                                    .min(ACTIVATE_MAX_WINDOW_STEPS)
                                    .max(start.saturating_add(1));
                                act.window = Some((start, end));
                            }
                        }
                    }
                }
                1 => {
                    let end = v.round().clamp(0.0, f32::from(ACTIVATE_MAX_WINDOW_STEPS)) as u16;
                    if end == 0 {
                        act.window = None;
                    } else {
                        let start = act.window.map_or(0, |(s, _)| s).min(end.saturating_sub(1));
                        act.window = Some((start, end));
                    }
                }
                2 => {
                    act.phase_offset_steps = v
                        .round()
                        .clamp(f32::from(SECTION_PHASE_MIN), f32::from(SECTION_PHASE_MAX))
                        as i16;
                }
                3 => {
                    act.transpose_semitones = v.round().clamp(
                        f32::from(SECTION_TRANSPOSE_MIN),
                        f32::from(SECTION_TRANSPOSE_MAX),
                    ) as i8;
                }
                4 => {
                    let p = v.round().clamp(0.0, 8.0) as u8;
                    act.pass = (p > 0).then_some(p);
                }
                5 => {
                    act.suppress = v.round() >= 0.5;
                }
                _ => return false,
            },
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
