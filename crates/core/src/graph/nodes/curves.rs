//! Modulation curves, harmonic degree progressions (`CurveSpec`, `CurvePoint`,
//! `SegmentShape`), and multi-target parameter controllers (`MacroSpec`).

use super::{lin, param_table, NodeSpec, PCT};
use crate::graph::ids::ParamId;
use crate::graph::params::{ChoiceEnum, ParamSpec, ValueScale};
use crate::music::{MAX_DEGREE, MIN_DEGREE};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const MAX_CURVE_LENGTH_STEPS: u16 = 4_096;
const MAX_CURVE_POINTS: usize = 1_024;

fn default_length_steps() -> u16 {
    16
}

crate::define_choice_enum! {
    /// Phase clock domain driving a [`CurveSpec`].
    #[derive(Default)]
    pub enum CurveClock [array] {
        #[default]
        Section => ("section", "Section", ["0", "sec"]),
        Song => ("song", "Song", ["1"]),
        Trigger => ("trigger", "Trigger", ["2", "trig"]),
    }
}

crate::define_choice_enum! {
    /// Value range domain emitted by a [`CurveSpec`].
    #[derive(Default)]
    pub enum CurveDomain [array] {
        /// Unipolar normalized modulation `[0.0, 1.0]`.
        #[default]
        Unipolar => ("unipolar", "Unipolar", ["0", "uni"]),
        /// Bipolar normalized modulation `[-1.0, 1.0]`.
        Bipolar => ("bipolar", "Bipolar", ["1", "bip"]),
        /// 0-indexed relative scale-degree shift (`MIN_DEGREE..=MAX_DEGREE`), where `0.0` is unison /
        /// tonic no-op (`+0` degrees) and `±1.0` steps one diatonic scale degree up or down.
        ///
        /// Contrasts intentionally with [`super::generators::PitchSpec::Degree`], which uses
        /// 1-indexed musical scale degrees (`1` = root, `3` = third, `5` = fifth, with `0` rejected).
        Degrees => ("degrees", "Degrees", ["2", "deg"]),
    }
}

impl CurveDomain {
    #[inline]
    pub const fn value_bounds(self) -> (f32, f32) {
        match self {
            Self::Unipolar => (0.0, 1.0),
            Self::Bipolar => (-1.0, 1.0),
            Self::Degrees => (MIN_DEGREE as f32, MAX_DEGREE as f32),
        }
    }
}

/// Segment interpolation shape between adjacent [`CurvePoint`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SegmentShape {
    #[default]
    Hold,
    Linear,
    Smooth,
    Exp(f32),
}

/// Breakpoint inside a [`CurveSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub step_pos: f32,
    pub value: f32,
    #[serde(default)]
    pub shape: SegmentShape,
}

/// Deterministic SplitMix64 step-quantized generator configuration for [`CurveSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveSeed {
    pub seed: u32,
    pub min: f32,
    pub max: f32,
}

#[inline]
fn splitmix64_unit_f32(seed: u32, step: u32) -> f32 {
    let mut z = ((u64::from(seed) << 32) | u64::from(step)).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 40) as f32) * (1.0 / ((1_u32 << 24) - 1) as f32)
}

/// Unified step/breakpoint modulation curve and harmonic degree progression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveSpec {
    #[serde(default = "default_length_steps")]
    pub length_steps: u16,
    #[serde(default)]
    pub clock: CurveClock,
    #[serde(default)]
    pub domain: CurveDomain,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<CurvePoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<CurveSeed>,
}

impl Default for CurveSpec {
    fn default() -> Self {
        Self {
            length_steps: 16,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: Vec::new(),
            seed: None,
        }
    }
}

impl CurveSpec {
    pub const PARAM_LENGTH: ParamId = ParamId(0);
    pub const PARAM_CLOCK: ParamId = ParamId(1);
    pub const PARAM_DOMAIN: ParamId = ParamId(2);

    /// Sample the looping breakpoint or seeded step curve at `step_pos`.
    pub fn sample(&self, step_pos: f32) -> f32 {
        let len_u16 = self.length_steps.max(1);
        let len = f32::from(len_u16);
        let pos = if step_pos.is_finite() {
            step_pos.rem_euclid(len)
        } else {
            0.0
        };
        let Some(first) = self.points.first() else {
            if let Some(cs) = self.seed {
                let step_idx = (pos.floor().max(0.0) as u32) % u32::from(len_u16);
                let u = splitmix64_unit_f32(cs.seed, step_idx);
                return cs.min + (cs.max - cs.min) * u;
            }
            return 0.0;
        };
        if self.points.len() == 1 {
            return first.value;
        }
        let next = self.points.partition_point(|p| p.step_pos <= pos);
        let next = if next == self.points.len() { 0 } else { next };
        let prev = if next == 0 {
            self.points.len() - 1
        } else {
            next - 1
        };
        let (a, b) = (self.points[prev], self.points[next]);
        let (span, elapsed) = if next == 0 {
            let wrap_span = (len - a.step_pos) + b.step_pos;
            let wrap_elapsed = if pos >= a.step_pos {
                pos - a.step_pos
            } else {
                (len - a.step_pos) + pos
            };
            (wrap_span, wrap_elapsed)
        } else {
            (b.step_pos - a.step_pos, pos - a.step_pos)
        };
        if span <= 1e-6 {
            return a.value;
        }
        let t = (elapsed / span).clamp(0.0, 1.0);
        let shaped = match a.shape {
            SegmentShape::Hold => return a.value,
            SegmentShape::Linear => t,
            SegmentShape::Smooth => t * t * (3.0 - 2.0 * t),
            SegmentShape::Exp(k) => {
                let k = if k.is_finite() {
                    k.clamp(-16.0, 16.0)
                } else {
                    0.0
                };
                if k.abs() < 1e-4 {
                    t
                } else {
                    ((k * t).exp() - 1.0) / (k.exp() - 1.0)
                }
            }
        };
        a.value + (b.value - a.value) * shaped
    }
}

param_table!(
    CURVE_SPECS = [
        (
            0,
            N,
            "Length",
            lin(1.0, MAX_CURVE_LENGTH_STEPS as f32, 1.0, "steps"),
            15.0 / ((MAX_CURVE_LENGTH_STEPS - 1) as f32),
            Structural
        ),
        (
            1,
            C,
            "Clock",
            ValueScale::Choice(<CurveClock as ChoiceEnum>::LABELS),
            0.0,
            Structural
        ),
        (
            2,
            D,
            "Domain",
            ValueScale::Choice(<CurveDomain as ChoiceEnum>::LABELS),
            0.0,
            Structural
        ),
    ]
);

impl NodeSpec for CurveSpec {
    fn kind_label(&self) -> &'static str {
        "Curve"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        CURVE_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(f32::from(self.length_steps)),
            1 => Some(self.clock.to_index() as f32),
            2 => Some(self.domain.to_index() as f32),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => {
                self.length_steps = v.round().clamp(1.0, MAX_CURVE_LENGTH_STEPS as f32) as u16;
                let max_pos = f32::from(self.length_steps);
                self.points.retain(|pt| pt.step_pos <= max_pos);
            }
            1 => self.clock = CurveClock::from_index(v.round().max(0.0) as usize),
            2 => {
                self.domain = CurveDomain::from_index(v.round().max(0.0) as usize);
                let (vmin, vmax) = self.domain.value_bounds();
                for pt in &mut self.points {
                    pt.value = pt.value.clamp(vmin, vmax);
                }
                if let Some(cs) = &mut self.seed {
                    cs.min = cs.min.clamp(vmin, vmax);
                    cs.max = cs.max.clamp(cs.min, vmax);
                }
            }
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ensure!(
            (1..=MAX_CURVE_LENGTH_STEPS).contains(&self.length_steps)
                && self.points.len() <= MAX_CURVE_POINTS,
            "Curve length_steps ({}) or point count ({}) out of bounds",
            self.length_steps,
            self.points.len()
        );
        let max_pos = f32::from(self.length_steps);
        let (vmin, vmax) = self.domain.value_bounds();
        if let Some(cs) = self.seed {
            ensure!(
                cs.min.is_finite()
                    && cs.max.is_finite()
                    && cs.min <= cs.max
                    && (vmin..=vmax).contains(&cs.min)
                    && (vmin..=vmax).contains(&cs.max),
                "Curve seed bounds ({}, {}) must satisfy {vmin} <= min <= max <= {vmax}",
                cs.min,
                cs.max
            );
        }
        let mut prev = -1.0_f32;
        for pt in &self.points {
            ensure!(
                pt.step_pos.is_finite()
                    && (0.0..=max_pos).contains(&pt.step_pos)
                    && pt.step_pos >= prev
                    && pt.value.is_finite()
                    && (vmin..=vmax).contains(&pt.value),
                "Curve point (step_pos={}, value={}) out of domain or unsorted",
                pt.step_pos,
                pt.value
            );
            if let SegmentShape::Exp(k) = pt.shape {
                ensure!(
                    k.is_finite() && (-16.0..=16.0).contains(&k),
                    "Curve Exp curvature must be within -16.0..=16.0, got {k}"
                );
            }
            prev = pt.step_pos;
        }
        Ok(())
    }
}

/// First-class multi-target parameter macro node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroSpec {
    #[serde(default)]
    pub value: f32,
    #[serde(default)]
    pub bipolar: bool,
}

impl MacroSpec {
    pub const PARAM_VALUE: ParamId = ParamId(0);
    pub const PARAM_BIPOLAR: ParamId = ParamId(1);

    #[inline]
    pub fn signal_output(effective_norm: f32, bipolar: bool) -> f32 {
        let n = if effective_norm.is_finite() {
            effective_norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if bipolar {
            n * 2.0 - 1.0
        } else {
            n
        }
    }
}

param_table!(
    MACRO_SPECS = [
        (0, V, "Value", PCT, 0.0, Continuous),
        (1, B, "Bipolar", ValueScale::Bool, 0.0, Structural),
    ]
);

impl NodeSpec for MacroSpec {
    fn kind_label(&self) -> &'static str {
        "Macro"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        MACRO_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(self.value),
            1 => Some(f32::from(u8::from(self.bipolar))),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => self.value = v.clamp(0.0, 1.0),
            1 => self.bipolar = v >= 0.5,
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ensure!(
            self.value.is_finite() && (0.0..=1.0).contains(&self.value),
            "Macro value must be within 0.0..=1.0, got {}",
            self.value
        );
        Ok(())
    }
}
