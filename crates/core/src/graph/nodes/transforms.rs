//! Polymorphic event & time algebra (`TransformOp`, 16 atomic operators).

use super::generators::MAX_RATCHET;
use super::{lin, param_table, semi, NodeSpec, BIP_PCT, PCT};
use crate::graph::params::{ParamSpec, ValueScale};
use crate::music::{DEFAULT_GATE, MIN_GATE_STEPS};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

const MAX_NESTED_EVERY_DEPTH: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransposeMode {
    #[default]
    Semitones,
    Degrees,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArpMode {
    #[default]
    Up,
    Down,
    UpDown,
    Random,
}

/// Atomic polymorphic event & time algebra operator (`Events -> Events`, 16 operators).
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
    Mask,
    Shape,
    Concat,
    Stack,
}

param_table!(
    TX_TRANSPOSE_SPECS = [
        (0, T, "Amount", semi(-48, 48), 0.5, Continuous),
        (
            1,
            M,
            "Mode",
            ValueScale::Choice(&["Semitones", "Degrees"]),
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
            ValueScale::Choice(&["Up", "Down", "Up-Down", "Random"]),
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
        (1, S, "Seed", lin(0.0, 1_000.0, 1.0, ""), 0.0, OnTrigger),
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
            Self::Degrade { prob, .. } => {
                ensure!(
                    prob.is_finite() && (0.0..=1.0).contains(prob),
                    "Degrade prob must be within 0.0..=1.0"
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
            Self::Follow { .. }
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
            Self::Mask => "Mask",
            Self::Shape => "Shape",
            Self::Concat => "Concat",
            Self::Stack => "Stack",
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
            Self::Reverse | Self::Mask | Self::Shape | Self::Concat | Self::Stack => &[],
        }
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match (self, id) {
            (Self::Transpose { amount, .. }, 0) => Some(f32::from(*amount)),
            (Self::Transpose { mode, .. }, 1) => Some(*mode as u8 as f32),
            (Self::Fold { low_midi, .. }, 0) => Some(f32::from(*low_midi)),
            (Self::Fold { high_midi, .. }, 1) => Some(f32::from(*high_midi)),
            (Self::Arp { mode, .. }, 0) => Some(*mode as u8 as f32),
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
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match (self, id) {
            (Self::Transpose { amount, .. }, 0) => *amount = v.round() as i16,
            (Self::Transpose { mode, .. }, 1) => {
                *mode = if v.round() >= 1.0 {
                    TransposeMode::Degrees
                } else {
                    TransposeMode::Semitones
                }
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
                *mode = match v.round() as usize {
                    1 => ArpMode::Down,
                    2 => ArpMode::UpDown,
                    3 => ArpMode::Random,
                    _ => ArpMode::Up,
                }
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
            (Self::Degrade { seed, .. }, 1) => *seed = v.round().max(0.0) as u32,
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
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        self.validate()
    }
}
