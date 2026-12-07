//! Polymorphic event & time algebra (`TransformOp`, 18 atomic operators).

use super::generators::MAX_RATCHET;
use super::{lin, param_table, semi, NodeSpec, BIP_PCT, PCT};
use crate::graph::ids::{ParamId, ParamTarget};
use crate::graph::params::{ChoiceEnum, ParamSpec, ValueScale};
use crate::music::{DEFAULT_GATE, MIN_GATE_STEPS};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

const MAX_NESTED_EVERY_DEPTH: usize = 4;
pub const MAX_DEGRADE_SEED: u32 = 65_535;
pub const SAMPLE_PITCH_OFFSET_MIN: i8 = -48;
pub const SAMPLE_PITCH_OFFSET_MAX: i8 = 48;

fn default_extract_midi() -> u8 {
    60
}

crate::define_choice_enum! {
    #[derive(Default)]
    pub enum TransposeMode [array] {
        #[default]
        Semitones => ("semitones", "Semitones", ["0", "semi", "st"]),
        Degrees => ("degrees", "Degrees", ["1", "deg"]),
    }
}

crate::define_choice_enum! {
    #[derive(Default)]
    pub enum ArpMode [array] {
        #[default]
        Up => ("up", "Up", ["0"]),
        Down => ("down", "Down", ["1"]),
        UpDown => ("up_down", "Up-Down", ["2", "updown"]),
        Random => ("random", "Random", ["3", "rnd", "rand"]),
    }
}

/// Atomic polymorphic event & time algebra operator (`Events -> Events` / `Events × Control -> Events`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransformOp {
    Transpose {
        amount: i16,
        #[serde(default)]
        mode: TransposeMode,
    },
    Fold {
        low_midi: u8,
        high_midi: u8,
    },
    Arp {
        #[serde(default)]
        mode: ArpMode,
        rate_div: u8,
        octaves: u8,
        gate: f32,
    },
    Follow {
        #[serde(default)]
        voice_lead: bool,
    },
    Velocity {
        scale: f32,
    },
    TimeScale {
        num: u8,
        den: u8,
    },
    Swing {
        amount: f32,
    },
    Rotate {
        steps: i16,
    },
    Reverse,
    Ratchet {
        count: u8,
        #[serde(default)]
        decay: f32,
    },
    Degrade {
        prob: f32,
        #[serde(default)]
        seed: u32,
    },
    Every {
        period: u8,
        cycle_hit: u8,
        op: Box<TransformOp>,
    },
    SamplePitch {
        #[serde(default)]
        offset_degrees: i8,
    },
    Lock {
        target: ParamTarget,
    },
    Mask,
    Shape,
    Concat,
    Stack,
    ExtractRhythm {
        #[serde(default = "default_extract_midi")]
        pitch_midi: u8,
    },
    ExtractContour {
        #[serde(default = "default_extract_midi")]
        anchor_midi: u8,
    },
}

impl TransformOp {
    pub const PARAM_TRANSPOSE_AMOUNT: ParamId = ParamId(0);
    pub const PARAM_TRANSPOSE_MODE: ParamId = ParamId(1);
    pub const PARAM_FOLD_LOW: ParamId = ParamId(0);
    pub const PARAM_FOLD_HIGH: ParamId = ParamId(1);
    pub const PARAM_ARP_MODE: ParamId = ParamId(0);
    pub const PARAM_ARP_RATE: ParamId = ParamId(1);
    pub const PARAM_ARP_OCTAVES: ParamId = ParamId(2);
    pub const PARAM_ARP_GATE: ParamId = ParamId(3);
    pub const PARAM_FOLLOW_VOICE_LEAD: ParamId = ParamId(0);
    pub const PARAM_VELOCITY_SCALE: ParamId = ParamId(0);
    pub const PARAM_TIMESCALE_NUM: ParamId = ParamId(0);
    pub const PARAM_TIMESCALE_DEN: ParamId = ParamId(1);
    pub const PARAM_SWING_AMOUNT: ParamId = ParamId(0);
    pub const PARAM_ROTATE_STEPS: ParamId = ParamId(0);
    pub const PARAM_RATCHET_COUNT: ParamId = ParamId(0);
    pub const PARAM_RATCHET_DECAY: ParamId = ParamId(1);
    pub const PARAM_DEGRADE_PROB: ParamId = ParamId(0);
    pub const PARAM_DEGRADE_SEED: ParamId = ParamId(1);
    pub const PARAM_EVERY_PERIOD: ParamId = ParamId(0);
    pub const PARAM_EVERY_HIT: ParamId = ParamId(1);
    pub const PARAM_SAMPLE_PITCH_OFFSET: ParamId = ParamId(0);
    pub const PARAM_EXTRACT_RHYTHM_PITCH: ParamId = ParamId(0);
    pub const PARAM_EXTRACT_CONTOUR_ANCHOR: ParamId = ParamId(0);
}

param_table!(
    TX_TRANSPOSE_SPECS = [
        (0, T, "Amount", semi(-48, 48), 0.5, Continuous),
        (
            1,
            M,
            "Mode",
            ValueScale::Choice(<TransposeMode as ChoiceEnum>::LABELS),
            0.0,
            Structural
        ),
    ]
);
param_table!(
    TX_FOLD_SPECS = [
        (
            0,
            O,
            "Low MIDI",
            lin(0.0, 127.0, 1.0, ""),
            48.0 / 127.0,
            Continuous
        ),
        (
            1,
            I,
            "High MIDI",
            lin(0.0, 127.0, 1.0, ""),
            72.0 / 127.0,
            Continuous
        ),
    ]
);
param_table!(
    TX_ARP_SPECS = [
        (
            0,
            M,
            "Mode",
            ValueScale::Choice(<ArpMode as ChoiceEnum>::LABELS),
            0.0,
            OnTrigger
        ),
        (1, R, "Rate", lin(1.0, 16.0, 1.0, "x"), 0.0, Continuous),
        (2, O, "Octaves", lin(1.0, 4.0, 1.0, "oct"), 0.0, Continuous),
        (
            3,
            G,
            "Gate",
            lin(MIN_GATE_STEPS, 4.0, 0.05, "steps"),
            (DEFAULT_GATE - MIN_GATE_STEPS) / (4.0 - MIN_GATE_STEPS),
            Continuous
        ),
    ]
);
param_table!(TX_FOLLOW_SPECS = [(0, V, "Voice Lead", ValueScale::Bool, 0.0, Continuous)]);
param_table!(TX_VELOCITY_SPECS = [(0, V, "Scale", lin(0.0, 2.0, 0.05, "x"), 0.5, Continuous)]);
param_table!(
    TX_TIMESCALE_SPECS = [
        (0, N, "Numerator", lin(1.0, 16.0, 1.0, ""), 0.0, Structural),
        (
            1,
            D,
            "Denominator",
            lin(1.0, 16.0, 1.0, ""),
            0.0,
            Structural
        ),
    ]
);
param_table!(TX_SWING_SPECS = [(0, S, "Swing", lin(0.0, 0.5, 0.01, ""), 0.0, Continuous)]);
param_table!(
    TX_ROTATE_SPECS = [(
        0,
        R,
        "Steps",
        lin(-64.0, 64.0, 1.0, "steps"),
        0.5,
        Continuous
    )]
);
param_table!(
    TX_RATCHET_SPECS = [
        (
            0,
            C,
            "Count",
            lin(1.0, MAX_RATCHET as f32, 1.0, "x"),
            1.0 / 7.0,
            Continuous
        ),
        (1, D, "Decay", BIP_PCT, 0.5, Continuous),
    ]
);
param_table!(
    TX_DEGRADE_SPECS = [
        (0, P, "Probability", PCT, 1.0, Continuous),
        (
            1,
            S,
            "Seed",
            lin(0.0, MAX_DEGRADE_SEED as f32, 1.0, ""),
            0.0,
            OnTrigger
        ),
    ]
);
param_table!(
    TX_EVERY_SPECS = [
        (
            0,
            P,
            "Period",
            lin(1.0, 64.0, 1.0, ""),
            3.0 / 63.0,
            Structural
        ),
        (
            1,
            C,
            "Cycle Hit",
            lin(1.0, 64.0, 1.0, ""),
            3.0 / 63.0,
            Structural
        ),
    ]
);
param_table!(
    TX_SAMPLE_PITCH_SPECS = [(
        0,
        O,
        "Offset",
        lin(
            SAMPLE_PITCH_OFFSET_MIN as f32,
            SAMPLE_PITCH_OFFSET_MAX as f32,
            1.0,
            "deg"
        ),
        0.5,
        Continuous
    )]
);
param_table!(
    TX_EXTRACT_RHYTHM_SPECS = [(
        0,
        P,
        "Pitch MIDI",
        lin(0.0, 127.0, 1.0, ""),
        60.0 / 127.0,
        Continuous
    )]
);
param_table!(
    TX_EXTRACT_CONTOUR_SPECS = [(
        0,
        A,
        "Anchor MIDI",
        lin(0.0, 127.0, 1.0, ""),
        60.0 / 127.0,
        Continuous
    )]
);

impl TransformOp {
    pub fn validate(&self) -> Result<()> {
        self.validate_depth(0)
    }

    fn validate_depth(&self, depth: usize) -> Result<()> {
        ensure!(
            depth <= MAX_NESTED_EVERY_DEPTH,
            "Transform Every nesting exceeds max depth {MAX_NESTED_EVERY_DEPTH}"
        );
        match self {
            Self::Transpose { amount, .. } => {
                ensure!(
                    (-48..=48).contains(amount),
                    "Transpose amount must be within -48..=48"
                );
            }
            Self::Fold {
                low_midi,
                high_midi,
            } => {
                ensure!(
                    low_midi <= high_midi && *high_midi <= 127,
                    "Fold bounds must satisfy 0 <= low_midi <= high_midi <= 127"
                );
            }
            Self::Arp {
                rate_div,
                octaves,
                gate,
                ..
            } => {
                ensure!(
                    (1..=16).contains(rate_div)
                        && (1..=4).contains(octaves)
                        && gate.is_finite()
                        && (MIN_GATE_STEPS..=4.0).contains(gate),
                    "Arp parameters out of bounds"
                );
            }
            Self::Velocity { scale } => {
                ensure!(
                    scale.is_finite() && (0.0..=2.0).contains(scale),
                    "Velocity scale must be within 0.0..=2.0"
                );
            }
            Self::TimeScale { num, den } => {
                ensure!(
                    (1..=16).contains(num) && (1..=16).contains(den),
                    "TimeScale num and den must be 1..=16"
                );
            }
            Self::Swing { amount } => {
                ensure!(
                    amount.is_finite() && (0.0..=0.5).contains(amount),
                    "Swing amount must be within 0.0..=0.5"
                );
            }
            Self::Rotate { steps } => {
                ensure!(
                    (-64..=64).contains(steps),
                    "Rotate steps must be within -64..=64"
                );
            }
            Self::Ratchet { count, decay } => {
                ensure!(
                    (1..=MAX_RATCHET).contains(count)
                        && decay.is_finite()
                        && (-1.0..=1.0).contains(decay),
                    "Ratchet count or decay out of bounds"
                );
            }
            Self::Degrade { prob, seed } => {
                ensure!(
                    prob.is_finite() && (0.0..=1.0).contains(prob) && *seed <= MAX_DEGRADE_SEED,
                    "Degrade prob (0.0..=1.0) or seed (0..={MAX_DEGRADE_SEED}) out of bounds"
                );
            }
            Self::Every {
                period,
                cycle_hit,
                op,
            } => {
                ensure!(
                    (1..=64).contains(period) && (1..=*period).contains(cycle_hit),
                    "Every requires 1 <= cycle_hit <= period <= 64"
                );
                op.validate_depth(depth + 1)?;
            }
            Self::SamplePitch { offset_degrees } => {
                ensure!(
                    (SAMPLE_PITCH_OFFSET_MIN..=SAMPLE_PITCH_OFFSET_MAX).contains(offset_degrees),
                    "SamplePitch offset_degrees must be within {SAMPLE_PITCH_OFFSET_MIN}..={SAMPLE_PITCH_OFFSET_MAX}"
                );
            }
            Self::ExtractRhythm { pitch_midi } => {
                ensure!(
                    *pitch_midi <= 127,
                    "ExtractRhythm pitch_midi must be within 0..=127, got {pitch_midi}"
                );
            }
            Self::ExtractContour { anchor_midi } => {
                ensure!(
                    *anchor_midi <= 127,
                    "ExtractContour anchor_midi must be within 0..=127, got {anchor_midi}"
                );
            }
            Self::Follow { .. }
            | Self::Lock { .. }
            | Self::Reverse
            | Self::Mask
            | Self::Shape
            | Self::Concat
            | Self::Stack => {}
        }
        Ok(())
    }
}

impl NodeSpec for TransformOp {
    fn kind_label(&self) -> &'static str {
        match self {
            Self::Transpose { .. } => "Transpose",
            Self::Fold { .. } => "Fold",
            Self::Arp { .. } => "Arp",
            Self::Follow { .. } => "Follow",
            Self::Velocity { .. } => "Velocity",
            Self::TimeScale { .. } => "TimeScale",
            Self::Swing { .. } => "Swing",
            Self::Rotate { .. } => "Rotate",
            Self::Reverse => "Reverse",
            Self::Ratchet { .. } => "Ratchet",
            Self::Degrade { .. } => "Degrade",
            Self::Every { .. } => "Every",
            Self::SamplePitch { .. } => "SamplePitch",
            Self::Lock { .. } => "Lock",
            Self::Mask => "Mask",
            Self::Shape => "Shape",
            Self::Concat => "Concat",
            Self::Stack => "Stack",
            Self::ExtractRhythm { .. } => "ExtractRhythm",
            Self::ExtractContour { .. } => "ExtractContour",
        }
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        match self {
            Self::Transpose { .. } => TX_TRANSPOSE_SPECS,
            Self::Fold { .. } => TX_FOLD_SPECS,
            Self::Arp { .. } => TX_ARP_SPECS,
            Self::Follow { .. } => TX_FOLLOW_SPECS,
            Self::Velocity { .. } => TX_VELOCITY_SPECS,
            Self::TimeScale { .. } => TX_TIMESCALE_SPECS,
            Self::Swing { .. } => TX_SWING_SPECS,
            Self::Rotate { .. } => TX_ROTATE_SPECS,
            Self::Ratchet { .. } => TX_RATCHET_SPECS,
            Self::Degrade { .. } => TX_DEGRADE_SPECS,
            Self::Every { .. } => TX_EVERY_SPECS,
            Self::SamplePitch { .. } => TX_SAMPLE_PITCH_SPECS,
            Self::ExtractRhythm { .. } => TX_EXTRACT_RHYTHM_SPECS,
            Self::ExtractContour { .. } => TX_EXTRACT_CONTOUR_SPECS,
            Self::Lock { .. }
            | Self::Reverse
            | Self::Mask
            | Self::Shape
            | Self::Concat
            | Self::Stack => &[],
        }
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match (self, id) {
            (Self::Transpose { amount, .. }, 0) => Some(f32::from(*amount)),
            (Self::Transpose { mode, .. }, 1) => Some(mode.to_index() as f32),
            (Self::Fold { low_midi, .. }, 0) => Some(f32::from(*low_midi)),
            (Self::Fold { high_midi, .. }, 1) => Some(f32::from(*high_midi)),
            (Self::Arp { mode, .. }, 0) => Some(mode.to_index() as f32),
            (Self::Arp { rate_div, .. }, 1) => Some(f32::from(*rate_div)),
            (Self::Arp { octaves, .. }, 2) => Some(f32::from(*octaves)),
            (Self::Arp { gate, .. }, 3) => Some(*gate),
            (Self::Follow { voice_lead }, 0) => Some(f32::from(u8::from(*voice_lead))),
            (Self::Velocity { scale }, 0) => Some(*scale),
            (Self::TimeScale { num, .. }, 0) => Some(f32::from(*num)),
            (Self::TimeScale { den, .. }, 1) => Some(f32::from(*den)),
            (Self::Swing { amount }, 0) => Some(*amount),
            (Self::Rotate { steps }, 0) => Some(f32::from(*steps)),
            (Self::Ratchet { count, .. }, 0) => Some(f32::from(*count)),
            (Self::Ratchet { decay, .. }, 1) => Some(*decay),
            (Self::Degrade { prob, .. }, 0) => Some(*prob),
            (Self::Degrade { seed, .. }, 1) => Some(*seed as f32),
            (Self::Every { period, .. }, 0) => Some(f32::from(*period)),
            (Self::Every { cycle_hit, .. }, 1) => Some(f32::from(*cycle_hit)),
            (Self::SamplePitch { offset_degrees }, 0) => Some(f32::from(*offset_degrees)),
            (Self::ExtractRhythm { pitch_midi }, 0) => Some(f32::from(*pitch_midi)),
            (Self::ExtractContour { anchor_midi }, 0) => Some(f32::from(*anchor_midi)),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match (self, id) {
            (Self::Transpose { amount, .. }, 0) => *amount = v.round() as i16,
            (Self::Transpose { mode, .. }, 1) => {
                *mode = TransposeMode::from_index(v.round().max(0.0) as usize);
            }
            (
                Self::Fold {
                    low_midi,
                    high_midi,
                },
                0,
            ) => {
                *low_midi = v.round().clamp(0.0, 127.0) as u8;
                *high_midi = (*high_midi).max(*low_midi);
            }
            (
                Self::Fold {
                    low_midi,
                    high_midi,
                },
                1,
            ) => {
                *high_midi = v.round().clamp(0.0, 127.0) as u8;
                *low_midi = (*low_midi).min(*high_midi);
            }
            (Self::Arp { mode, .. }, 0) => {
                *mode = ArpMode::from_index(v.round().max(0.0) as usize);
            }
            (Self::Arp { rate_div, .. }, 1) => *rate_div = v.round().clamp(1.0, 16.0) as u8,
            (Self::Arp { octaves, .. }, 2) => *octaves = v.round().clamp(1.0, 4.0) as u8,
            (Self::Arp { gate, .. }, 3) => *gate = v,
            (Self::Follow { voice_lead }, 0) => *voice_lead = v >= 0.5,
            (Self::Velocity { scale }, 0) => *scale = v,
            (Self::TimeScale { num, .. }, 0) => *num = v.round().clamp(1.0, 16.0) as u8,
            (Self::TimeScale { den, .. }, 1) => *den = v.round().clamp(1.0, 16.0) as u8,
            (Self::Swing { amount }, 0) => *amount = v,
            (Self::Rotate { steps }, 0) => *steps = v.round().clamp(-64.0, 64.0) as i16,
            (Self::Ratchet { count, .. }, 0) => {
                *count = v.round().clamp(1.0, MAX_RATCHET as f32) as u8
            }
            (Self::Ratchet { decay, .. }, 1) => *decay = v,
            (Self::Degrade { prob, .. }, 0) => *prob = v,
            (Self::Degrade { seed, .. }, 1) => {
                *seed = v.round().clamp(0.0, MAX_DEGRADE_SEED as f32) as u32
            }
            (
                Self::Every {
                    period, cycle_hit, ..
                },
                0,
            ) => {
                *period = v.round().clamp(1.0, 64.0) as u8;
                *cycle_hit = (*cycle_hit).min(*period);
            }
            (
                Self::Every {
                    period, cycle_hit, ..
                },
                1,
            ) => *cycle_hit = (v.round().clamp(1.0, 64.0) as u8).min(*period),
            (Self::SamplePitch { offset_degrees }, 0) => {
                *offset_degrees = v.round().clamp(
                    SAMPLE_PITCH_OFFSET_MIN as f32,
                    SAMPLE_PITCH_OFFSET_MAX as f32,
                ) as i8
            }
            (Self::ExtractRhythm { pitch_midi }, 0) => {
                *pitch_midi = v.round().clamp(0.0, 127.0) as u8
            }
            (Self::ExtractContour { anchor_midi }, 0) => {
                *anchor_midi = v.round().clamp(0.0, 127.0) as u8
            }
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        self.validate()
    }
}
