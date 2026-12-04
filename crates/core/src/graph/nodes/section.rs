//! Score structure (`SectionSpec`), `Δ` section inheritance (`SectionDelta`, `ResolvedSection`),
//! and musical key/scale specification (`ScaleSpec`).

use super::{lin, param_table, semi, NodeSpec};
use crate::graph::ids::{NodeId, ParamId, ParamTarget};
use crate::graph::params::ParamSpec;
use crate::graph::project::ProjectGraph;
use crate::music::{
    named_scale, pitch_midi, scale_label, scale_name, TimeSignature, DEFAULT_BPM, MAX_BPM, MIN_BPM,
    NAMED_SCALES,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BARS: u16 = 2_048;
pub const MAX_SECTION_INHERITANCE_DEPTH: usize = 8;
pub const SECTION_CAPO_MIN: i8 = -12;
pub const SECTION_CAPO_MAX: i8 = 12;
pub const SECTION_PHASE_MIN: i16 = -64;
pub const SECTION_PHASE_MAX: i16 = 64;
pub const SECTION_TRANSPOSE_MIN: i8 = -24;
pub const SECTION_TRANSPOSE_MAX: i8 = 24;

/// Serializable musical root pitch and ascending semitone scale intervals composing [`crate::music`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScaleSpec {
    pub root_midi: u8,
    pub intervals: Vec<i8>,
}

impl Default for ScaleSpec {
    fn default() -> Self {
        Self::minor(60)
    }
}

impl ScaleSpec {
    pub fn new(root_midi: u8, intervals: Vec<i8>) -> Result<Self> {
        let spec = Self {
            root_midi,
            intervals,
        };
        spec.validate()?;
        Ok(spec)
    }

    pub fn major(root_midi: u8) -> Self {
        Self {
            root_midi: root_midi.min(127),
            intervals: NAMED_SCALES[0].intervals.to_vec(),
        }
    }

    pub fn minor(root_midi: u8) -> Self {
        Self {
            root_midi: root_midi.min(127),
            intervals: NAMED_SCALES[1].intervals.to_vec(),
        }
    }

    pub fn from_named(root_midi: u8, name: &str) -> Option<Self> {
        named_scale(name).map(|intervals| Self {
            root_midi: root_midi.min(127),
            intervals,
        })
    }

    pub fn id(&self) -> &'static str {
        scale_name(&self.intervals)
    }

    pub fn label(&self) -> &'static str {
        scale_label(&self.intervals)
    }

    pub fn degree_to_midi(&self, degree: i16, accidental: i8, octave: i8) -> u8 {
        pitch_midi(
            self.root_midi,
            &self.intervals,
            degree,
            accidental,
            i32::from(octave) * 12,
        )
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.root_midi <= 127, "Scale root_midi must be 0..=127");
        ensure!(
            !self.intervals.is_empty() && self.intervals.len() <= 12 && self.intervals[0] == 0,
            "Scale must contain 1..=12 semitone intervals starting at 0"
        );
        ensure!(
            self.intervals.iter().all(|&i| (0..12).contains(&i))
                && self.intervals.windows(2).all(|w| w[0] < w[1]),
            "Scale intervals must be strictly ascending within 0..12"
        );
        Ok(())
    }
}

/// Local diff applied on top of an inherited `base_section` in [`SectionSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SectionDelta {
    Activate {
        node: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<(u16, u16)>,
    },
    Suppress {
        node: NodeId,
    },
    Swap {
        inherited: NodeId,
        replacement: NodeId,
    },
    Pin {
        target: ParamTarget,
        norm: f32,
    },
    MuteOverride {
        node: NodeId,
        muted: bool,
    },
    PhaseOffset {
        node: NodeId,
        steps: i16,
    },
    Transpose {
        node: NodeId,
        semitones: i8,
    },
}

impl SectionDelta {
    #[inline]
    pub const fn activate(node: NodeId) -> Self {
        Self::Activate { node, window: None }
    }

    #[inline]
    pub const fn activate_window(node: NodeId, start_step: u16, end_step: u16) -> Self {
        Self::Activate {
            node,
            window: Some((start_step, end_step)),
        }
    }

    #[inline]
    pub const fn suppress(node: NodeId) -> Self {
        Self::Suppress { node }
    }

    #[inline]
    pub const fn swap(inherited: NodeId, replacement: NodeId) -> Self {
        Self::Swap {
            inherited,
            replacement,
        }
    }

    #[inline]
    pub const fn pin(target: ParamTarget, norm: f32) -> Self {
        Self::Pin { target, norm }
    }

    #[inline]
    pub const fn mute_override(node: NodeId, muted: bool) -> Self {
        Self::MuteOverride { node, muted }
    }

    #[inline]
    pub const fn phase_offset(node: NodeId, steps: i16) -> Self {
        Self::PhaseOffset { node, steps }
    }

    #[inline]
    pub const fn transpose(node: NodeId, semitones: i8) -> Self {
        Self::Transpose { node, semitones }
    }
}

/// Score section definition with local conductor overrides, nonlinear roadmap markers,
/// inherit-aware capo, and `Δ` orchestration deltas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionSpec {
    pub bars: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_signature: Option<TimeSignature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<ScaleSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capo: Option<i8>,
    #[serde(default)]
    pub is_segno: bool,
    #[serde(default)]
    pub is_coda: bool,
    #[serde(default)]
    pub is_fine: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_section: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deltas: Vec<SectionDelta>,
}

impl Default for SectionSpec {
    fn default() -> Self {
        Self {
            bars: 4,
            bpm: None,
            time_signature: None,
            scale: None,
            swing: None,
            capo: None,
            is_segno: false,
            is_coda: false,
            is_fine: false,
            base_section: None,
            deltas: Vec::new(),
        }
    }
}

/// Effective conductor state, roadmap markers, active root generators, harmony source,
/// pinned parameter overrides, per-node mute overrides, phase offsets, and transposes
/// resolved across a section's `base_section` `Δ` chain by [`crate::graph::resolve_section_orchestration`].
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSection {
    pub section_id: NodeId,
    pub bars: u16,
    pub bpm: f64,
    pub time_signature: TimeSignature,
    pub scale: ScaleSpec,
    pub swing: f32,
    pub capo: i8,
    pub is_segno: bool,
    pub is_coda: bool,
    pub is_fine: bool,
    pub active_nodes: BTreeSet<NodeId>,
    pub active_windows: BTreeMap<NodeId, (u16, u16)>,
    pub harmony_source: Option<NodeId>,
    pub pins: BTreeMap<ParamTarget, f32>,
    pub mute_overrides: BTreeMap<NodeId, bool>,
    pub phase_offsets: BTreeMap<NodeId, i16>,
    pub transposes: BTreeMap<NodeId, i8>,
}

impl ResolvedSection {
    /// Sounding active node set after applying section-level muting and per-node `MuteOverride`s.
    pub fn effective_active_nodes(&self, graph: &ProjectGraph) -> BTreeSet<NodeId> {
        let sec_muted = self
            .mute_overrides
            .get(&self.section_id)
            .copied()
            .unwrap_or_else(|| graph.node(self.section_id).is_some_and(|n| n.muted));
        if sec_muted {
            return BTreeSet::new();
        }
        let mut active = self.active_nodes.clone();
        for (&nid, &muted) in &self.mute_overrides {
            if muted {
                active.remove(&nid);
            }
        }
        active
    }
}

impl SectionSpec {
    pub const PARAM_BARS: ParamId = ParamId(0);
    pub const PARAM_BPM: ParamId = ParamId(1);
    pub const PARAM_SWING: ParamId = ParamId(2);
    pub const PARAM_CAPO: ParamId = ParamId(3);

    /// Read a `Section` parameter normalized in `[0.0, 1.0]`, resolving inherited `bpm`, `swing`,
    /// and `capo` from `resolved` whenever the local optional override is `None`.
    pub fn read_resolved_param_norm(&self, id: ParamId, resolved: &ResolvedSection) -> Option<f32> {
        let spec = SECTION_SPECS
            .get(usize::from(id.0))
            .filter(|s| s.id == id)?;
        let native = match id.0 {
            0 => f32::from(self.bars),
            1 => self.bpm.unwrap_or(resolved.bpm) as f32,
            2 => self.swing.unwrap_or(resolved.swing),
            3 => f32::from(self.capo.unwrap_or(resolved.capo)),
            _ => return None,
        };
        Some(spec.normalize(native))
    }

    /// Clear an optional local conductor override (`BPM`, `Swing`, or `Capo`) back to `None` (`inherit`).
    /// Returns `true` when an override was present and cleared.
    pub fn clear_param_override(&mut self, id: ParamId) -> bool {
        match id.0 {
            1 => self.bpm.take().is_some(),
            2 => self.swing.take().is_some(),
            3 => self.capo.take().is_some(),
            _ => false,
        }
    }
}

param_table!(
    SECTION_SPECS = [
        (
            0,
            B,
            "Bars",
            lin(1.0, MAX_BARS as f32, 1.0, "bars"),
            3.0 / 2047.0,
            Structural
        ),
        (
            1,
            T,
            "BPM",
            lin(MIN_BPM as f32, MAX_BPM as f32, 0.5, "BPM"),
            ((DEFAULT_BPM - MIN_BPM) / (MAX_BPM - MIN_BPM)) as f32,
            Continuous
        ),
        (2, S, "Swing", lin(0.0, 0.5, 0.01, ""), 0.0, Continuous),
        (
            3,
            C,
            "Capo",
            semi(SECTION_CAPO_MIN as i16, SECTION_CAPO_MAX as i16),
            0.5,
            Structural
        ),
    ]
);

impl NodeSpec for SectionSpec {
    fn kind_label(&self) -> &'static str {
        "Section"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        SECTION_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(f32::from(self.bars)),
            1 => Some(self.bpm.unwrap_or(DEFAULT_BPM) as f32),
            2 => Some(self.swing.unwrap_or(0.0)),
            3 => Some(f32::from(self.capo.unwrap_or(0))),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => self.bars = v.round().clamp(1.0, MAX_BARS as f32) as u16,
            1 => self.bpm = Some(f64::from(v)),
            2 => self.swing = Some(v),
            3 => {
                self.capo = Some(
                    v.round()
                        .clamp(f32::from(SECTION_CAPO_MIN), f32::from(SECTION_CAPO_MAX))
                        as i8,
                )
            }
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ensure!(
            (1..=MAX_BARS).contains(&self.bars),
            "Section bars must be 1..={MAX_BARS}"
        );
        if let Some(bpm) = self.bpm {
            ensure!(
                bpm.is_finite() && (MIN_BPM..=MAX_BPM).contains(&bpm),
                "Section BPM must be finite and within {MIN_BPM}..={MAX_BPM}"
            );
        }
        if let Some(ts) = self.time_signature {
            ts.validate()?;
        }
        if let Some(sc) = &self.scale {
            sc.validate()?;
        }
        if let Some(sw) = self.swing {
            ensure!(
                sw.is_finite() && (0.0..=0.5).contains(&sw),
                "Section swing must be within 0.0..=0.5"
            );
        }
        if let Some(capo) = self.capo {
            ensure!(
                (SECTION_CAPO_MIN..=SECTION_CAPO_MAX).contains(&capo),
                "Section capo must be within {SECTION_CAPO_MIN}..={SECTION_CAPO_MAX}, got {capo}"
            );
        }
        for delta in &self.deltas {
            match *delta {
                SectionDelta::Activate {
                    window: Some((start, end)),
                    ..
                } => {
                    ensure!(
                        start < end,
                        "Section Activate window ({start}..{end}) requires start_step < end_step"
                    );
                }
                SectionDelta::Pin { norm, .. } => {
                    ensure!(
                        norm.is_finite() && (0.0..=1.0).contains(&norm),
                        "Section Pin norm must be within 0.0..=1.0"
                    );
                }
                SectionDelta::PhaseOffset { steps, .. } => {
                    ensure!(
                        (SECTION_PHASE_MIN..=SECTION_PHASE_MAX).contains(&steps),
                        "Section PhaseOffset steps must be within {SECTION_PHASE_MIN}..={SECTION_PHASE_MAX}, got {steps}"
                    );
                }
                SectionDelta::Transpose { semitones, .. } => {
                    ensure!(
                        (SECTION_TRANSPOSE_MIN..=SECTION_TRANSPOSE_MAX).contains(&semitones),
                        "Section Transpose semitones must be within {SECTION_TRANSPOSE_MIN}..={SECTION_TRANSPOSE_MAX}, got {semitones}"
                    );
                }
                SectionDelta::Activate { window: None, .. }
                | SectionDelta::Suppress { .. }
                | SectionDelta::Swap { .. }
                | SectionDelta::MuteOverride { .. } => {}
            }
        }
        Ok(())
    }
}
