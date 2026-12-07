//! Orthogonal [`Node`] & [`NodeBody`] taxonomy decomposed into cohesive domain submodules
//! (`section`, `generators`, `curves`, `transforms`, `dsp`, `effects`) behind a unified
//! [`NodeSpec`] contract.

pub mod curves;
pub mod dsp;
pub mod effects;
pub mod generators;
pub mod section;
pub mod split;
pub mod transforms;
pub mod variation;

pub use curves::{
    CurveClock, CurveDomain, CurvePoint, CurveSeed, CurveSpec, MacroSpec, SegmentShape,
    MAX_CURVE_LENGTH_STEPS,
};
pub use dsp::AudioInSpec;
pub use effects::{is_bus_insert_body, BusRole, BusSpec};
pub use generators::{
    ChordVoicing, EuclidSpec, NoteSpan, NotesSpec, PhraseClock, PitchSpec, TupletGroup,
    DEFAULT_DUR_TICKS, MAX_BARS_PER_PATTERN, MAX_CHORD_TONES, MAX_DUR_TICKS, MAX_LOCKS_PER_NOTE,
    MAX_PATTERN_TICKS, MAX_RATCHET, MIN_DUR_TICKS, TICKS_PER_BEAT, TICKS_PER_STEP,
};
pub use section::{
    ResolvedSection, ScaleSpec, SectionDelta, SectionSpec, MAX_BARS, MAX_SECTION_INHERITANCE_DEPTH,
    SECTION_CAPO_MAX, SECTION_CAPO_MIN, SECTION_PHASE_MAX, SECTION_PHASE_MIN,
    SECTION_TRANSPOSE_MAX, SECTION_TRANSPOSE_MIN,
};
pub use split::SplitSpec;
pub use transforms::{
    ArpMode, TransformOp, TransposeMode, MAX_DEGRADE_SEED, SAMPLE_PITCH_OFFSET_MAX,
    SAMPLE_PITCH_OFFSET_MIN,
};
pub use variation::{
    VariationOverride, VariationSpec, MAX_VARIATION_ADDITIONS, MAX_VARIATION_MUTED_TICKS,
    MAX_VARIATION_OVERRIDES, VARIATION_TRANSPOSE_MAX, VARIATION_TRANSPOSE_MIN,
    VARIATION_VEL_SCALE_MAX, VARIATION_VEL_SCALE_MIN,
};

use crate::graph::ids::{GroupId, NodeId, ParamId};
use crate::graph::params::{ParamSpec, ValueScale};
use crate::mixer::{ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch};
use crate::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub(crate) fn validate_printable_name(name: &str, max_chars: usize, what: &str) -> Result<()> {
    let trimmed = name.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.chars().count() <= max_chars
            && !name.chars().any(char::is_control),
        "{what} name must be 1..={max_chars} printable characters"
    );
    Ok(())
}

/// Shared parameter and validation contract implemented by every [`NodeBody`] payload type.
pub(crate) trait NodeSpec {
    fn kind_label(&self) -> &'static str;
    fn param_specs(&self) -> &'static [ParamSpec];
    fn read_native_param(&self, id: u16) -> Option<f32>;
    fn write_denorm_param(&mut self, id: u16, denorm: f32) -> bool;
    fn validate_spec(&self) -> Result<()>;
}

pub(crate) const fn lin(min: f32, max: f32, step: f32, unit: &'static str) -> ValueScale {
    ValueScale::Linear {
        min,
        max,
        step,
        unit,
    }
}
pub(crate) const fn hz(min_hz: f32, max_hz: f32) -> ValueScale {
    ValueScale::LogHz { min_hz, max_hz }
}
pub(crate) const fn db(min_db: f32, max_db: f32, step_db: f32) -> ValueScale {
    ValueScale::DbLinear {
        min_db,
        max_db,
        step_db,
    }
}
pub(crate) const fn semi(min: i16, max: i16) -> ValueScale {
    ValueScale::Semitones { min, max }
}
pub(crate) const PCT: ValueScale = ValueScale::Percent { bipolar: false };
pub(crate) const BIP_PCT: ValueScale = ValueScale::Percent { bipolar: true };

macro_rules! param_table {
    ($name:ident = [ $( ($id:literal, $tag:ident, $lbl:literal, $sc:expr, $def:expr, $pol:ident) ),* $(,)? ]) => {
        const $name: &[$crate::graph::params::ParamSpec] = &[
            $( $crate::graph::params::ParamSpec::new(
                $id,
                $crate::graph::ids::SafeTag::$tag,
                $lbl,
                $sc,
                $def,
                $crate::graph::params::UpdatePolicy::$pol,
            ), )*
        ];
    };
}
pub(crate) use param_table;

macro_rules! impl_dsp_node_spec {
    ($ty:ty, $label:expr, $specs:ident, $validate_fn:expr, { $( $idx:literal => $kind:ident $field:ident $( ($arg:ty) )? ),* $(,)? }) => {
        impl $crate::graph::nodes::NodeSpec for $ty {
            fn kind_label(&self) -> &'static str {
                ($label)(self)
            }

            fn param_specs(&self) -> &'static [$crate::graph::params::ParamSpec] {
                $specs
            }

            fn read_native_param(&self, id: u16) -> Option<f32> {
                match id {
                    $( $idx => Some(impl_dsp_node_spec!(@get $kind, self.$field)), )*
                    _ => None,
                }
            }

            fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
                match id {
                    $( $idx => { impl_dsp_node_spec!(@set $kind, self.$field, v $(, $arg)?); true } )*
                    _ => false,
                }
            }

            fn validate_spec(&self) -> ::anyhow::Result<()> {
                ($validate_fn)(self)
            }
        }
    };
    (@get f32, $f:expr) => { $f };
    (@get u8, $f:expr) => { f32::from($f) };
    (@get choice, $f:expr) => { $f.to_index() as f32 };
    (@set f32, $f:expr, $v:expr) => { $f = $v };
    (@set u8, $f:expr, $v:expr) => { $f = $v.round().max(0.0) as u8 };
    (@set choice, $f:expr, $v:expr, $cty:ty) => { $f = <$cty>::from_index($v.round().max(0.0) as usize) };
}
pub(crate) use impl_dsp_node_spec;

/// First-class node inside a [`crate::graph::ProjectGraph`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<GroupId>,
    pub body: NodeBody,
}

impl Node {
    pub fn new(id: NodeId, name: impl Into<String>, body: NodeBody) -> Self {
        Self {
            id,
            name: name.into(),
            muted: false,
            solo: false,
            group: None,
            body,
        }
    }
}

/// Full orthogonal node body taxonomy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "spec",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum NodeBody {
    Section(SectionSpec),
    Notes(NotesSpec),
    Euclidean(EuclidSpec),
    Curve(CurveSpec),
    Macro(MacroSpec),
    Transform(TransformOp),
    Variation(VariationSpec),
    Split(SplitSpec),
    Vco(VcoModule),
    Sampler(SamplerModule),
    Noise(NoiseModule),
    AudioIn(AudioInSpec),
    Env(EnvModule),
    Lfo(LfoModule),
    Filter(FilterModule),
    Drive(DriveModule),
    #[serde(rename = "lofi")]
    LoFi(LoFiModule),
    Resonator(ResonatorModule),
    Vca(VcaModule),
    Eq(EqPatch),
    Compressor(CompressorPatch),
    Limiter(LimiterPatch),
    Chorus(ChorusPatch),
    Delay(DelayPatch),
    Reverb(ReverbPatch),
    Bus(BusSpec),
}

macro_rules! dispatch_node_body {
    ($body:expr, $inner:pat => $expr:expr) => {
        match $body {
            NodeBody::Section($inner) => $expr,
            NodeBody::Notes($inner) => $expr,
            NodeBody::Euclidean($inner) => $expr,
            NodeBody::Curve($inner) => $expr,
            NodeBody::Macro($inner) => $expr,
            NodeBody::Transform($inner) => $expr,
            NodeBody::Variation($inner) => $expr,
            NodeBody::Split($inner) => $expr,
            NodeBody::Vco($inner) => $expr,
            NodeBody::Sampler($inner) => $expr,
            NodeBody::Noise($inner) => $expr,
            NodeBody::AudioIn($inner) => $expr,
            NodeBody::Env($inner) => $expr,
            NodeBody::Lfo($inner) => $expr,
            NodeBody::Filter($inner) => $expr,
            NodeBody::Drive($inner) => $expr,
            NodeBody::LoFi($inner) => $expr,
            NodeBody::Resonator($inner) => $expr,
            NodeBody::Vca($inner) => $expr,
            NodeBody::Eq($inner) => $expr,
            NodeBody::Compressor($inner) => $expr,
            NodeBody::Limiter($inner) => $expr,
            NodeBody::Chorus($inner) => $expr,
            NodeBody::Delay($inner) => $expr,
            NodeBody::Reverb($inner) => $expr,
            NodeBody::Bus($inner) => $expr,
        }
    };
}

impl NodeBody {
    pub fn kind_label(&self) -> &'static str {
        dispatch_node_body!(self, s => s.kind_label())
    }

    pub fn param_specs(&self) -> &'static [ParamSpec] {
        dispatch_node_body!(self, s => s.param_specs())
    }

    #[inline]
    pub fn param_spec(&self, id: ParamId) -> Option<&'static ParamSpec> {
        self.param_specs()
            .get(usize::from(id.0))
            .filter(|s| s.id == id)
    }

    pub fn read_param_norm(&self, id: ParamId) -> Option<f32> {
        let spec = self.param_spec(id)?;
        let native = dispatch_node_body!(self, s => s.read_native_param(id.0))?;
        Some(spec.normalize(native))
    }

    pub fn write_param_norm(&mut self, id: ParamId, norm: f32) -> bool {
        let Some(spec) = self.param_spec(id) else {
            return false;
        };
        let denorm = spec.denormalize(norm);
        dispatch_node_body!(self, s => s.write_denorm_param(id.0, denorm))
    }

    pub fn validate(&self) -> Result<()> {
        dispatch_node_body!(self, s => s.validate_spec())
    }
}
