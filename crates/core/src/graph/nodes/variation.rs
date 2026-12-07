//! Live-linked sparse non-destructive event [`VariationSpec`] (`NodeBody::Variation`).
//!
//! Tracks edits to an upstream Material node (`Notes`, `Euclidean`, `Transform`, or another
//! `Variation`) while applying local muted ticks, per-hit timing/pitch/velocity/gate overrides,
//! extra layered `NoteSpan` additions, and modulatable global transpose / velocity scale.

use super::generators::{NoteSpan, MAX_PATTERN_TICKS};
use super::{lin, param_table, semi, NodeSpec};
use crate::graph::ids::ParamId;
use crate::graph::params::ParamSpec;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const MAX_VARIATION_MUTED_TICKS: usize = 256;
pub const MAX_VARIATION_OVERRIDES: usize = 256;
pub const MAX_VARIATION_ADDITIONS: usize = 256;
pub const VARIATION_TRANSPOSE_MIN: i8 = -24;
pub const VARIATION_TRANSPOSE_MAX: i8 = 24;
pub const VARIATION_VEL_SCALE_MIN: f32 = 0.0;
pub const VARIATION_VEL_SCALE_MAX: f32 = 2.0;

fn default_one() -> f32 {
    1.0
}

/// Sparse non-destructive modification applied to an upstream event matched by period-local tick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariationOverride {
    /// Upstream event `start_tick` within its period (`0..MAX_PATTERN_TICKS`).
    pub target_tick: u32,
    /// Signed tick offset applied to the matched event (`-MAX_PATTERN_TICKS..=MAX_PATTERN_TICKS`).
    #[serde(default)]
    pub tick_delta: i32,
    /// Chromatic semitone shift applied to the matched event (`-48..=+48`).
    #[serde(default)]
    pub transpose_semitones: i8,
    /// Optional replacement velocity (`0.01..=1.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<f32>,
    /// Optional gate multiplier (`0.05..=8.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_scale: Option<f32>,
}

impl VariationOverride {
    pub fn at_tick(target_tick: u32) -> Self {
        Self {
            target_tick,
            tick_delta: 0,
            transpose_semitones: 0,
            velocity: None,
            gate_scale: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        let max_t = MAX_PATTERN_TICKS as i32;
        ensure!(
            self.target_tick < MAX_PATTERN_TICKS,
            "Variation override target_tick {} exceeds MAX_PATTERN_TICKS ({MAX_PATTERN_TICKS})",
            self.target_tick
        );
        ensure!(
            (-max_t..=max_t).contains(&self.tick_delta),
            "Variation override tick_delta {} out of bounds",
            self.tick_delta
        );
        ensure!(
            (-48..=48).contains(&self.transpose_semitones),
            "Variation override transpose {} out of -48..=48",
            self.transpose_semitones
        );
        if let Some(v) = self.velocity {
            ensure!(
                v.is_finite() && (0.01..=1.0).contains(&v),
                "Variation override velocity must be within 0.01..=1.0, got {v}"
            );
        }
        if let Some(gs) = self.gate_scale {
            ensure!(
                gs.is_finite() && (0.05..=8.0).contains(&gs),
                "Variation override gate_scale must be within 0.05..=8.0, got {gs}"
            );
        }
        Ok(())
    }
}

/// Live-linked sparse delta over an upstream `Events` Material node (`InPort::MainIn -> OutPort::Out`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariationSpec {
    /// Period-local upstream ticks (`960 PPQ`) suppressed in this variation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_ticks: Vec<u32>,
    /// Sparse per-event overrides matched by period-local tick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<VariationOverride>,
    /// Extra additive note spans layered on top of the live upstream stream.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additions: Vec<NoteSpan>,
    /// Global chromatic transpose delta (`-24..=+24` semitones).
    #[serde(default)]
    pub transpose: i8,
    /// Global velocity multiplier (`0.0..=2.0`, default `1.0`).
    #[serde(default = "default_one")]
    pub velocity_scale: f32,
}

impl Default for VariationSpec {
    fn default() -> Self {
        Self {
            muted_ticks: Vec::new(),
            overrides: Vec::new(),
            additions: Vec::new(),
            transpose: 0,
            velocity_scale: 1.0,
        }
    }
}

impl VariationSpec {
    pub const PARAM_TRANSPOSE: ParamId = ParamId(0);
    pub const PARAM_VELOCITY_SCALE: ParamId = ParamId(1);

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.muted_ticks.len() <= MAX_VARIATION_MUTED_TICKS,
            "Variation exceeds MAX_VARIATION_MUTED_TICKS ({MAX_VARIATION_MUTED_TICKS})"
        );
        for &t in &self.muted_ticks {
            ensure!(
                t < MAX_PATTERN_TICKS,
                "Variation muted tick {t} exceeds MAX_PATTERN_TICKS ({MAX_PATTERN_TICKS})"
            );
        }
        ensure!(
            self.overrides.len() <= MAX_VARIATION_OVERRIDES,
            "Variation exceeds MAX_VARIATION_OVERRIDES ({MAX_VARIATION_OVERRIDES})"
        );
        for ov in &self.overrides {
            ov.validate()?;
        }
        ensure!(
            self.additions.len() <= MAX_VARIATION_ADDITIONS,
            "Variation exceeds MAX_VARIATION_ADDITIONS ({MAX_VARIATION_ADDITIONS})"
        );
        for span in &self.additions {
            span.validate(MAX_PATTERN_TICKS)?;
        }
        ensure!(
            (VARIATION_TRANSPOSE_MIN..=VARIATION_TRANSPOSE_MAX).contains(&self.transpose),
            "Variation transpose must be within {VARIATION_TRANSPOSE_MIN}..={VARIATION_TRANSPOSE_MAX}, got {}",
            self.transpose
        );
        ensure!(
            self.velocity_scale.is_finite()
                && (VARIATION_VEL_SCALE_MIN..=VARIATION_VEL_SCALE_MAX)
                    .contains(&self.velocity_scale),
            "Variation velocity_scale must be finite and within {VARIATION_VEL_SCALE_MIN}..={VARIATION_VEL_SCALE_MAX}"
        );
        Ok(())
    }
}

param_table!(
    VARIATION_SPECS = [
        (
            0,
            T,
            "Transpose",
            semi(
                VARIATION_TRANSPOSE_MIN as i16,
                VARIATION_TRANSPOSE_MAX as i16
            ),
            0.5,
            Continuous
        ),
        (1, V, "Velocity", lin(0.0, 2.0, 0.05, "x"), 0.5, Continuous),
    ]
);

impl NodeSpec for VariationSpec {
    fn kind_label(&self) -> &'static str {
        "Variation"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        VARIATION_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(f32::from(self.transpose)),
            1 => Some(self.velocity_scale),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => {
                self.transpose = v.round().clamp(
                    f32::from(VARIATION_TRANSPOSE_MIN),
                    f32::from(VARIATION_TRANSPOSE_MAX),
                ) as i8;
            }
            1 => {
                self.velocity_scale = v.clamp(VARIATION_VEL_SCALE_MIN, VARIATION_VEL_SCALE_MAX);
            }
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        self.validate()
    }
}
