//! Node type/mode queries, conductor & voice context resolution, unified parameter
//! resolution, step/value evaluation, previewing, graph pointer queries, and pitch conversion.

use super::{
    Boundary, Consumer, ContextMode, Id, InstanceAt, Lane, LiveFlags, Modulation, Node, NodeBody,
    NodeOverrideScope, NodeType, NodeValue, Placement, PlacementSample, PreviewStep, Project,
    Section, SectionInstance, TransformOp, ValuePoint, ValueUnit, VoiceSlots, MAX_DEPTH,
    MAX_LITERAL_STEPS, SWING_AMOUNT,
};
use cadence_dsp::{math::{sanitize_bpm, MAX_TEMPO_BPM, MIN_TEMPO_BPM}};
use cadence_sound::mixer::{EffectKind, OutParam, Rack, RackModTarget, RackRef, RackRole};
use crate::music::{self};
use cadence_music::event::NoteEvent;
use crate::params::EntityRef;
use cadence_sound::control::InstrumentParam;
use crate::params::ParamContext;
use crate::params::ParamRef;
use crate::params::ParamSpec;
use cadence_sound::mixer::ValueMode;
use anyhow::{bail, ensure, Context, Result};
use std::collections::{HashMap, HashSet};
use crate::params::ConductorSlotParam;
use crate::params::NodeParam;
use crate::params::VoiceSlotParam;

/// Context in which a node is evaluated: the key that turns degrees into pitches, the
/// inherited harmony offset added where notes enter a chain, the song clock for driven
/// score parameters, and any active normalized live values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EvalContext<'a> {
    pub root_midi: u8,
    pub scale: &'a [i8],
    pub harmony: i16,
    pub song_step: Option<u64>,
    pub context_mode: ContextMode,
    pub sheet_owner: Option<InstanceAt>,
    pub override_scope: Option<NodeOverrideScope>,
    pub live_values: &'a [(ParamRef, f32)],
}

impl EvalContext<'_> {
    /// The MIDI note `pitch` sounds in this context's key.
    pub fn midi_of(&self, pitch: music::Pitch) -> u8 {
        pitch.midi(self.root_midi, self.scale)
    }
}

/// What a chain takes from the conductor/voice context around it. `false` where an active
/// (non-bypassed) transform in the chain sets its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inheritance {
    pub harmony: bool,
    pub feel: bool,
}

/// Resolved Conductor anchor for a placement or evaluation query.
///
/// Distinguishes anchoring to the Song's own conductor (ignoring section overrides) from
/// anchoring to a specific section instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConductorAnchor {
    Song,
    Instance(InstanceAt),
}

type EvalMemoKey = (Id, i64, Option<u64>, Option<NodeOverrideScope>);

/// Shared per-query memoization table across `evaluate_memoized`, `evaluate_notes_events_memoized`,
/// and `evaluate_rhythm_offsets_memoized`. Keying by `(node_id, time, song_step, override_scope)`
/// preserves exact evaluation for subgraphs with driven score parameters and visit-scoped
/// `node_overrides` (including cross-boundary `Swing`/`Ratchet` carry-over) while preventing
/// exponential re-evaluation across shared diamond DAGs.
#[derive(Default)]
pub(super) struct EvalMemo {
    pub(super) signatures: HashMap<(Id, Option<NodeOverrideScope>), (NodeType, u64)>,
    pub(super) node_values: HashMap<EvalMemoKey, NodeValue>,
    pub(super) notes: HashMap<EvalMemoKey, Vec<cadence_eval::evaluate::EvaluatedEvent>>,
    pub(super) rhythm_offsets: HashMap<EvalMemoKey, Vec<f32>>,
}

/// Evaluate a sorted `Values` breakpoint sequence (`Hold` or wrapped `Ramp`) at arbitrary step time.
///
/// Returns `None` when `period == 0` or `points` is empty so callers can either report an error
/// (`Project::value_inner`) or supply a domain fallback (e.g., `cadence-formats`).
pub fn eval_value_points(
    period: u32,
    mode: ValueMode,
    points: &[ValuePoint],
    time: f64,
) -> Option<f32> {
    if period == 0 || points.is_empty() || !time.is_finite() {
        return None;
    }
    let period_f = f64::from(period);
    let at = time.rem_euclid(period_f);
    let prior = points
        .iter()
        .rposition(|p| f64::from(p.step) <= at)
        .unwrap_or(points.len() - 1);
    if mode != ValueMode::Ramp || points.len() == 1 {
        return Some(points[prior].value);
    }
    let next = (prior + 1) % points.len();
    let a = points[prior];
    let b = points[next];
    let span_steps = if next > prior {
        i64::from(b.step) - i64::from(a.step)
    } else {
        i64::from(period) - i64::from(a.step) + i64::from(b.step)
    };
    let span = span_steps.max(1) as f64;
    let elapsed = (at - f64::from(a.step)).rem_euclid(period_f);
    Some(a.value + (b.value - a.value) * (elapsed / span).clamp(0.0, 1.0) as f32)
}

/// How direct `OutParam::Gain` modulation participates when resolving a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutGainMode {
    /// Compose fader trim (`section -> macro -> written`) with multiplicative `OutGainScale`
    /// (`live -> direct modulation`), matching the final effective output level.
    Effective,
    /// Resolve only the fader trim (`section -> macro -> written`), excluding direct
    /// `OutGainScale` modulation and live rides on that scale.
    FaderTrimOnly,
}

/// Time point for parameter resolution: static, discrete song step, or continuous song time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamTime {
    Static,
    Step(u64),
    Continuous(f64),
}

impl ParamTime {
    pub const fn from_step(step: Option<u64>) -> Self {
        match step {
            Some(step) => Self::Step(step),
            None => Self::Static,
        }
    }

    fn step(self) -> Option<u64> {
        match self {
            Self::Static => None,
            Self::Step(step) => Some(step),
            Self::Continuous(time) => time.is_finite().then(|| time.max(0.0).floor() as u64),
        }
    }

    fn modulation_time(self) -> Option<(f64, u64)> {
        match self {
            Self::Static => None,
            Self::Step(step) => Some((step as f64, step)),
            Self::Continuous(time) => {
                (time.is_finite() && time >= 0.0).then(|| (time, time.floor() as u64))
            }
        }
    }
}

#[derive(Clone, Copy)]
enum DynamicValue {
    Normalized(f32),
    Native(f32),
}

impl Project {
    pub fn node_type(&self, id: Id) -> Result<NodeType> {
        self.node_type_in(id, None)
    }

    pub fn node_type_in(&self, id: Id, scope: Option<NodeOverrideScope>) -> Result<NodeType> {
        self.signature_in(id, scope, 0, &mut HashSet::new(), &mut HashMap::new())
            .map(|x| x.0)
    }

    pub fn node_period(&self, id: Id) -> Result<u64> {
        self.node_period_in(id, None)
    }

    pub fn node_period_in(&self, id: Id, scope: Option<NodeOverrideScope>) -> Result<u64> {
        self.signature_in(id, scope, 0, &mut HashSet::new(), &mut HashMap::new())
            .map(|x| x.1)
    }

    /// Resolve the active `NodeOverrideScope` for a conductor anchor.
    pub fn override_scope_for(&self, anchor: ConductorAnchor) -> Option<NodeOverrideScope> {
        match anchor {
            ConductorAnchor::Song => None,
            ConductorAnchor::Instance(at) => {
                if self.instance(at.id).is_some() {
                    Some(NodeOverrideScope::Instance(at.id))
                } else if self.section(at.section).is_some() {
                    Some(NodeOverrideScope::Section(at.section))
                } else {
                    None
                }
            }
        }
    }

    /// Resolve the active `NodeOverrideScope` covering `song_step`, if any.
    pub fn override_scope_at(&self, song_step: u64) -> Option<NodeOverrideScope> {
        self.instance_at(song_step)
            .map(|(inst, _)| NodeOverrideScope::Instance(inst.id))
    }

    /// Single-hop lookup in `scope` (`SectionInstance.node_overrides` beats `Section.node_overrides`).
    pub(super) fn direct_node_override(
        &self,
        scope: Option<NodeOverrideScope>,
        id: Id,
    ) -> Option<(Id, NodeOverrideScope)> {
        match scope? {
            NodeOverrideScope::Section(sec_id) => {
                let sec = self.section(sec_id)?;
                sec.node_overrides
                    .iter()
                    .rev()
                    .find(|(target, _)| *target == id)
                    .map(|(_, rep)| (*rep, NodeOverrideScope::Section(sec.id)))
            }
            NodeOverrideScope::Instance(inst_id) => {
                let inst = self.instance(inst_id)?;
                if let Some((_, rep)) = inst
                    .node_overrides
                    .iter()
                    .rev()
                    .find(|(target, _)| *target == id)
                {
                    return Some((*rep, NodeOverrideScope::Instance(inst.id)));
                }
                let sec = self.section(inst.section)?;
                sec.node_overrides
                    .iter()
                    .rev()
                    .find(|(target, _)| *target == id)
                    .map(|(_, rep)| (*rep, NodeOverrideScope::Section(sec.id)))
            }
        }
    }

    /// Resolve `id` transitively through active `node_overrides` in `scope`, returning
    /// `(effective_id, winning_scope)`.
    pub fn resolve_node_override(
        &self,
        scope: Option<NodeOverrideScope>,
        id: Id,
    ) -> (Id, Option<NodeOverrideScope>) {
        if scope.is_none() {
            return (id, None);
        }
        let mut current = id;
        let mut winning = None;
        for _ in 0..MAX_DEPTH {
            let Some((next, hit_scope)) = self.direct_node_override(scope, current) else {
                break;
            };
            if next == current {
                break;
            }
            current = next;
            winning = Some(hit_scope);
        }
        (current, winning)
    }

    /// Editor coordinate period: literal `Notes`/`Rhythm` use their stored length while
    /// derived nodes use their full repeat period.
    pub fn editor_period(&self, id: Id) -> Result<usize> {
        let node = self.node(id).context("Source node missing")?;
        let period = match &node.body {
            NodeBody::Notes { length_steps, .. } => *length_steps as usize,
            NodeBody::Rhythm { steps } => steps.len(),
            _ => usize::try_from(self.node_period(id)?)
                .context("Source period exceeds editor coordinates")?,
        };
        ensure!(period > 0, "Source period must be positive");
        Ok(period)
    }

    /// Map a source clock, including a pickup before zero, to the editor's local step.
    pub fn editor_step(&self, id: Id, time: i64) -> Result<usize> {
        let period = i64::try_from(self.editor_period(id)?)?;
        Ok(time.rem_euclid(period) as usize)
    }

    /// Effective interpolation mode for a `Values` node, preserving `ValueMode::Ramp`
    /// through `Shift`, `Reverse`, `TimeScale`, `Every`, and `Concat` wrappers.
    pub fn value_mode(&self, id: Id) -> Result<ValueMode> {
        self.value_mode_in(id, None)
    }

    pub fn value_mode_in(&self, id: Id, scope: Option<NodeOverrideScope>) -> Result<ValueMode> {
        self.value_mode_depth(id, scope, 0)
    }

    fn value_mode_depth(
        &self,
        id: Id,
        scope: Option<NodeOverrideScope>,
        depth: usize,
    ) -> Result<ValueMode> {
        ensure!(depth < MAX_DEPTH, "Node depth exceeds {MAX_DEPTH}");
        let (id, _) = self.resolve_node_override(scope, id);
        let node = self
            .node(id)
            .with_context(|| format!("Missing node {id}"))?;
        match &node.body {
            NodeBody::Values { mode, .. } => Ok(*mode),
            NodeBody::SeededValues { .. } => Ok(ValueMode::Hold),
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() {
                    return self.value_mode_depth(*main, scope, depth + 1);
                }
                match op {
                    TransformOp::Shift { .. }
                    | TransformOp::Reverse
                    | TransformOp::TimeScale { .. } => {
                        self.value_mode_depth(*main, scope, depth + 1)
                    }
                    TransformOp::Every { .. } | TransformOp::Concat => {
                        if self.value_mode_depth(*main, scope, depth + 1)? == ValueMode::Ramp {
                            return Ok(ValueMode::Ramp);
                        }
                        for &s in side {
                            if self.value_mode_depth(s, scope, depth + 1)? == ValueMode::Ramp {
                                return Ok(ValueMode::Ramp);
                            }
                        }
                        Ok(ValueMode::Hold)
                    }
                    _ => Ok(ValueMode::Hold),
                }
            }
            _ => Ok(ValueMode::Hold),
        }
    }

    /// The section instance that covers `song_step`, with its section. Instances do not
    /// overlap, so there is at most one.
    pub fn instance_at(&self, song_step: u64) -> Option<(&SectionInstance, &Section)> {
        self.placed_sections().find(|(instance, section)| {
            let start = u64::from(instance.start_step);
            (start..start + u64::from(section.length_steps)).contains(&song_step)
        })
    }

    /// Every instance with its section, in file order.
    pub fn placed_sections(&self) -> impl Iterator<Item = (&SectionInstance, &Section)> {
        self.instances
            .iter()
            .filter_map(|instance| Some((instance, self.section(instance.section)?)))
    }

    /// The song's form: every instance with its section, in the order they play.
    pub fn form(&self) -> Vec<(&SectionInstance, &Section)> {
        let mut form: Vec<_> = self.placed_sections().collect();
        form.sort_by_key(|(instance, _)| instance.start_step);
        form
    }

    /// The instances of one section, in the order they play.
    pub fn instances_of(&self, section: Id) -> Vec<&SectionInstance> {
        let mut instances: Vec<_> = self
            .instances
            .iter()
            .filter(|instance| instance.section == section)
            .collect();
        instances.sort_by_key(|instance| instance.start_step);
        instances
    }

    /// Resolve the active section instance (or Song) covering `song_step`.
    pub fn conductor_at(&self, song_step: u64) -> ConductorAnchor {
        self.instance_at(song_step)
            .map_or(ConductorAnchor::Song, |(inst, _)| {
                ConductorAnchor::Instance(InstanceAt::from(inst))
            })
    }

    /// Resolve which conductor anchor (`Song` or a section `Instance`) supplies Conductor context
    /// (`key`, `harmony`, `feel`, `time_signature`) for a placement using `context` at `song_step`,
    /// given its sheet owner `owner`.
    pub fn conductor_owner(
        &self,
        song_step: u64,
        context: ContextMode,
        owner: Option<InstanceAt>,
    ) -> ConductorAnchor {
        match context {
            ContextMode::Follow => self.conductor_at(song_step),
            ContextMode::Own => owner.map_or(ConductorAnchor::Song, ConductorAnchor::Instance),
            ContextMode::Instance(id) => self
                .instance(id)
                .map(|inst| ConductorAnchor::Instance(InstanceAt::from(inst)))
                .unwrap_or_else(|| self.conductor_at(song_step)),
        }
    }

    fn resolve_conductor(
        &self,
        anchor: ConductorAnchor,
    ) -> Option<(Option<&SectionInstance>, &Section, u32)> {
        match anchor {
            ConductorAnchor::Song => None,
            ConductorAnchor::Instance(at) => {
                let inst = self.instance(at.id);
                let sec = self.section(at.section)?;
                Some((inst, sec, inst.map_or(at.start_step, |i| i.start_step)))
            }
        }
    }

    /// The key at `song_step`: `Instance.conductor.key` -> `Section.conductor.key` -> song key.
    pub fn key_at(&self, song_step: u64) -> (u8, &[i8]) {
        self.key_for(song_step, self.conductor_at(song_step))
    }

    /// The time signature at `song_step`: `Instance.conductor.time_signature` ->
    /// `Section.conductor.time_signature` -> `self.time_signature`.
    pub fn time_signature_at(&self, song_step: u64) -> cadence_music::time::TimeSignature {
        self.time_signature_for(song_step, self.conductor_at(song_step))
    }

    /// The time signature for an item at `song_step` with a resolved conductor anchor.
    pub fn time_signature_for(
        &self,
        _song_step: u64,
        anchor: ConductorAnchor,
    ) -> cadence_music::time::TimeSignature {
        if let Some((inst, sec, _)) = self.resolve_conductor(anchor) {
            if let Some(ts) = inst
                .and_then(|i| i.conductor.time_signature)
                .or(sec.conductor.time_signature)
            {
                return ts;
            }
        }
        self.time_signature
    }

    /// The key for an item at `song_step` with a resolved conductor anchor.
    pub fn key_for(&self, _song_step: u64, anchor: ConductorAnchor) -> (u8, &[i8]) {
        if let Some((inst, sec, _)) = self.resolve_conductor(anchor) {
            if let Some(key) = inst
                .and_then(|i| i.conductor.key.as_ref())
                .or(sec.conductor.key.as_ref())
            {
                return (key.root_midi(), key.scale());
            }
        }
        (self.root_midi, self.scale.as_slice())
    }

    /// The harmony at `song_step`: `(curve_node_id, curve_time)`.
    pub fn harmony_at(&self, song_step: u64) -> Option<(Id, u64)> {
        self.harmony_for(song_step, self.conductor_at(song_step))
    }

    /// The harmony for an item at `song_step`: checks `Instance.conductor.harmony` ->
    /// `Section.conductor.harmony` -> song harmony, clamping negative pickup offsets to step `0`.
    pub fn harmony_for(&self, song_step: u64, anchor: ConductorAnchor) -> Option<(Id, u64)> {
        if let Some((inst, sec, start_step)) = self.resolve_conductor(anchor) {
            if let Some(curve) = inst
                .and_then(|i| i.conductor.harmony)
                .or(sec.conductor.harmony)
            {
                let time = (song_step as i64 - i64::from(start_step)).max(0) as u64;
                return Some((curve, time));
            }
        }
        Some((self.harmony?, song_step))
    }

    /// Effective tempo in BPM at `song_step` (never anchored; always resolves by time).
    /// Inside a covering section, resolves section-level overrides (`live value -> direct
    /// modulation -> section value -> macro`) before `Instance.conductor.tempo` ->
    /// `Section.conductor.tempo`. Only when the section inherits (no section override or
    /// written tempo) does it fall back to `ParamRef::Song { Tempo }` overrides and `self.bpm`,
    /// clamped to `[MIN_TEMPO_BPM, MAX_TEMPO_BPM]`.
    pub fn tempo_at(&self, song_step: u64, live_values: &[(ParamRef, f32)]) -> f64 {
        if let Some((inst, sec)) = self.instance_at(song_step) {
            let sec_addr = ParamRef::Section {
                section: sec.id,
                slot: ConductorSlotParam::Tempo,
            };
            if let Some(v) = self
                .resolve_dynamic_native_at(sec_addr, Some(song_step), live_values)
                .filter(|v| v.is_finite())
            {
                return f64::from(v).clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
            }
            if let Some(written) = inst
                .conductor
                .tempo
                .or(sec.conductor.tempo)
                .filter(|v| v.is_finite())
            {
                return written.clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
            }
        }
        let song_addr = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        let bpm = self
            .resolve_dynamic_native_at(song_addr, Some(song_step), live_values)
            .filter(|v| v.is_finite())
            .map(f64::from)
            .unwrap_or(self.bpm.as_f64());
        sanitize_bpm(bpm)
    }

    /// Effective swing feel (`0.0..=0.45`) for an event at `song_step`.
    /// Returns `0.0` when `!inherits.feel`; otherwise checks `placement_voice.feel` ->
    /// `lane.voice.feel` (with `ParamRef::Lane { Feel }` dynamic overrides) -> conductor
    /// feel (Section dynamic overrides -> `Instance.conductor.feel` -> `Section.conductor.feel`;
    /// only if inheriting, falls back to Song dynamic overrides -> `self.feel`).
    pub fn feel_for(
        &self,
        song_step: u64,
        anchor: ConductorAnchor,
        lane: &Lane,
        placement_voice: &VoiceSlots,
        inherits: Inheritance,
        live_values: &[(ParamRef, f32)],
    ) -> f32 {
        self.feel_for_placement(
            song_step,
            anchor,
            lane,
            None,
            placement_voice,
            inherits,
            live_values,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn feel_for_placement(
        &self,
        song_step: u64,
        anchor: ConductorAnchor,
        lane: &Lane,
        placement_id: Option<Id>,
        placement_voice: &VoiceSlots,
        inherits: Inheritance,
        live_values: &[(ParamRef, f32)],
    ) -> f32 {
        if !inherits.feel {
            return 0.0;
        }
        if let Some(pid) = placement_id {
            let pl_addr = ParamRef::Placement {
                placement: pid,
                slot: VoiceSlotParam::Feel,
            };
            if let Some(feel) = self
                .resolve_param_native_at(pl_addr, Some(song_step), live_values)
                .filter(|v| v.is_finite())
            {
                return feel.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
            }
        }
        if let Some(feel) = placement_voice.feel.filter(|v| v.is_finite()) {
            return feel.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
        }
        let lane_addr = ParamRef::Lane {
            lane: lane.id,
            slot: VoiceSlotParam::Feel,
        };
        if let Some(feel) = self
            .resolve_param_native_at(lane_addr, Some(song_step), live_values)
            .filter(|v| v.is_finite())
        {
            return feel.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
        }
        self.conductor_feel_at(song_step, anchor, live_values)
    }

    /// Effective conductor swing feel (`0.0..=0.45`) at `song_step` (Section dynamic ->
    /// Instance/Section written -> Song dynamic -> Song written), ignoring voice overrides.
    pub fn conductor_feel_at(
        &self,
        song_step: u64,
        anchor: ConductorAnchor,
        live_values: &[(ParamRef, f32)],
    ) -> f32 {
        if let Some((inst, sec, _)) = self.resolve_conductor(anchor) {
            let sec_addr = ParamRef::Section {
                section: sec.id,
                slot: ConductorSlotParam::Feel,
            };
            if let Some(v) = self
                .resolve_dynamic_native_at(sec_addr, Some(song_step), live_values)
                .filter(|v| v.is_finite())
            {
                return v.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
            }
            if let Some(written) = inst
                .and_then(|i| i.conductor.feel)
                .or(sec.conductor.feel)
                .filter(|v| v.is_finite())
            {
                return written.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
            }
        }
        let song_addr = ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        };
        let feel = self
            .resolve_param_native_at(song_addr, Some(song_step), live_values)
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        feel.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end())
    }

    fn resolve_dynamic_native_at(
        &self,
        address: ParamRef,
        song_step: Option<u64>,
        live_values: &[(ParamRef, f32)],
    ) -> Option<f32> {
        match self.dynamic_value_depth(
            address,
            ParamTime::from_step(song_step),
            live_values,
            OutGainMode::Effective,
            0,
        )? {
            DynamicValue::Normalized(norm) => self.denormalize_param(address, norm),
            DynamicValue::Native(native) => Some(native),
        }
    }

    /// Single authoritative parameter precedence resolver across evaluation, compilation,
    /// and live UI projection: `live value -> direct modulation -> section value -> macro fan-out`.
    ///
    /// When `address` is `OutParam::Gain` with a direct modulation driver:
    /// - `OutGainMode::FaderTrimOnly` returns only the dynamic fader trim (`section -> macro`).
    /// - `OutGainMode::Effective` composes the fader trim (`section -> macro -> written`) with
    ///   multiplicative `OutGainScale` (`live -> direct modulation`).
    fn dynamic_value_depth(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        out_gain: OutGainMode,
        depth: usize,
    ) -> Option<DynamicValue> {
        let direct_gain_scale =
            address.is_out_gain() && !self.modulations.is_empty() && self.driver(address).is_some();
        if direct_gain_scale {
            let fader_dynamic = at
                .step()
                .filter(|_| !self.instances.is_empty())
                .and_then(|step| self.section_value_at(address, step))
                .map(|native| {
                    DynamicValue::Native(native.clamp(0.0, cadence_dsp::gain::MAX_CHANNEL_GAIN))
                })
                .or_else(|| {
                    (!self.macros.is_empty() && depth < MAX_DEPTH)
                        .then(|| self.macro_fanout_at(address, at, live_values, depth))
                        .flatten()
                        .map(DynamicValue::Normalized)
                });
            return match out_gain {
                OutGainMode::FaderTrimOnly => fader_dynamic,
                OutGainMode::Effective => {
                    let scale = (!live_values.is_empty())
                        .then(|| lookup_live_value(live_values, address))
                        .flatten()
                        .or_else(|| {
                            at.modulation_time().and_then(|(time, step)| {
                                self.modulation_at_depth(address, time, step, live_values, depth)
                            })
                        });
                    if scale.is_none() && fader_dynamic.is_none() {
                        return None;
                    }
                    let trim_native = match fader_dynamic {
                        Some(DynamicValue::Native(native)) => native,
                        Some(DynamicValue::Normalized(norm)) => OutParam::Gain.denormalize(norm),
                        None => self
                            .read_param_native(address)?
                            .clamp(0.0, cadence_dsp::gain::MAX_CHANNEL_GAIN),
                    };
                    Some(DynamicValue::Native(
                        (trim_native * scale.unwrap_or(1.0))
                            .clamp(0.0, cadence_dsp::gain::MAX_CHANNEL_GAIN),
                    ))
                }
            };
        }

        if !live_values.is_empty() {
            if let Some(norm) = lookup_live_value(live_values, address) {
                return Some(DynamicValue::Normalized(norm));
            }
        }
        if !self.modulations.is_empty() {
            if let Some((time, step)) = at.modulation_time() {
                if let Some(norm) =
                    self.modulation_at_depth(address, time, step, live_values, depth)
                {
                    return Some(DynamicValue::Normalized(norm));
                }
            }
        }
        if !self.instances.is_empty() {
            if let Some(step) = at.step() {
                if let Some(native) = self.section_value_at(address, step) {
                    return Some(DynamicValue::Native(native));
                }
            }
        }
        if !self.macros.is_empty() && depth < MAX_DEPTH {
            if let Some(norm) = self.macro_fanout_at(address, at, live_values, depth) {
                return Some(DynamicValue::Normalized(norm));
            }
        }
        None
    }

    pub(super) fn frame_value_at(
        &self,
        address: ParamRef,
        step: Option<u64>,
        live: &[(ParamRef, f32)],
    ) -> cadence_sound::rack::FrameValue {
        use cadence_sound::rack::FrameValue;
        match self.dynamic_value_depth(
            address,
            ParamTime::from_step(step),
            live,
            OutGainMode::Effective,
            0,
        ) {
            Some(DynamicValue::Normalized(value)) => FrameValue::Normalized(value),
            Some(DynamicValue::Native(frame)) => FrameValue::Native(frame.round() as usize),
            None => FrameValue::Written,
        }
    }

    /// The same controls and interpolation used at trigger time, before per-note locks.
    pub fn sampler_controls_at(
        &self,
        rack: Id,
        zone: u16,
        module: u16,
        time: f64,
        live: &[(ParamRef, f32)],
    ) -> cadence_sound::rack::FrameControls {
        use cadence_sound::rack::ModuleParam;
        let step = time.max(0.0).floor() as u64;
        let frac = (time - step as f64).clamp(0.0, 1.0) as f32;
        [
            ModuleParam::SampleStart,
            ModuleParam::SampleEnd,
            ModuleParam::LoopStart,
            ModuleParam::LoopEnd,
        ]
        .into_iter()
        .map(|param| {
            let address = ParamRef::Module {
                rack,
                zone,
                module,
                param,
            };
            let value = self.frame_value_at(address, Some(step), live);
            let value = if frac > 0.0 && self.sound_lane_mode(address) == ValueMode::Ramp {
                let next = (step.saturating_add(1)) % self.arrangement_steps().max(1) as u64;
                value.interpolate(self.frame_value_at(address, Some(next), live), frac)
            } else {
                value
            };
            (param, value)
        })
        .collect()
    }

    /// Context for a chain sounding at `song_step` following conductor context by time.
    pub fn context_at(&self, song_step: u64, inherits: Inheritance) -> EvalContext<'_> {
        self.context_for(song_step, self.conductor_at(song_step), inherits, &[])
    }

    /// Context for a chain sounding at `song_step` with a resolved conductor anchor
    /// and active live parameter values.
    pub fn context_for<'a>(
        &'a self,
        song_step: u64,
        anchor: ConductorAnchor,
        inherits: Inheritance,
        live_values: &'a [(ParamRef, f32)],
    ) -> EvalContext<'a> {
        self.context_for_placement(
            song_step,
            ContextMode::Follow,
            None,
            anchor,
            inherits,
            live_values,
        )
    }

    /// Resolve the conductor and the effective material graph for a placed voice.
    pub fn placement_context<'a>(
        &'a self,
        placement: &Placement,
        owner: Option<InstanceAt>,
        song_step: u64,
        live_values: &'a [(ParamRef, f32)],
    ) -> EvalContext<'a> {
        let anchor = self.conductor_owner(song_step, placement.context, owner);
        self.context_for_placement(
            song_step,
            placement.context,
            owner,
            anchor,
            self.inheritance_in(placement.node, self.override_scope_for(anchor)),
            live_values,
        )
    }

    /// Context for a placement or item sounding at `song_step`, preserving its authored
    /// `context_mode` and `sheet_owner` across preceding-step `Swing`/`Ratchet` carry-over.
    pub fn context_for_placement<'a>(
        &'a self,
        song_step: u64,
        context_mode: ContextMode,
        sheet_owner: Option<InstanceAt>,
        anchor: ConductorAnchor,
        inherits: Inheritance,
        live_values: &'a [(ParamRef, f32)],
    ) -> EvalContext<'a> {
        let override_scope = self.override_scope_for(anchor);
        let (root_midi, scale) = self.key_for(song_step, anchor);
        let harmony = match self.harmony_for(song_step, anchor) {
            Some((curve, time)) if inherits.harmony => self
                .value_inner_in(
                    curve,
                    time as f64,
                    Some(song_step),
                    override_scope,
                    live_values,
                )
                .map_or(0, |degrees| degrees.round() as i16),
            _ => 0,
        };
        EvalContext {
            root_midi,
            scale,
            harmony,
            song_step: Some(song_step),
            context_mode,
            sheet_owner,
            override_scope,
            live_values,
        }
    }

    /// Resolve the preceding-step evaluation context (`time - 1`, `song_step - 1`) for
    /// `Swing`/`Ratchet` carry-over, honoring `ctx.context_mode` (`Follow`, `Own`, or
    /// `Instance`) across section boundaries.
    pub(super) fn prev_step_eval_context<'a>(
        &'a self,
        ctx: &EvalContext<'a>,
        child: Id,
        time: i64,
    ) -> Option<EvalContext<'a>> {
        match ctx.song_step {
            Some(s) => s.checked_sub(1).map(|prev_step| {
                let anchor = self.conductor_owner(prev_step, ctx.context_mode, ctx.sheet_owner);
                let scope = self.override_scope_for(anchor);
                self.context_for_placement(
                    prev_step,
                    ctx.context_mode,
                    ctx.sheet_owner,
                    anchor,
                    self.inheritance_in(child, scope),
                    ctx.live_values,
                )
            }),
            None => (time > 0).then_some(*ctx),
        }
    }

    /// A node evaluated on its own: the song's key, no inherited harmony, no song clock.
    pub fn definition_context(&self) -> EvalContext<'_> {
        EvalContext {
            root_midi: self.root_midi,
            scale: &self.scale,
            harmony: 0,
            song_step: None,
            context_mode: ContextMode::Follow,
            sheet_owner: None,
            override_scope: None,
            live_values: &[],
        }
    }

    /// The modulation driving `target` (the last one written if multiple exist).
    pub fn driver(&self, target: ParamRef) -> Option<&Modulation> {
        self.modulations.iter().rev().find(|m| m.target == target)
    }

    /// True when `target` is driven by a modulation, a section/instance pinned value,
    /// or a macro binding.
    pub fn is_driven(&self, target: ParamRef) -> bool {
        self.driver(target).is_some()
            || self
                .sections
                .iter()
                .any(|s| s.values.iter().any(|(a, _)| *a == target))
            || self
                .instances
                .iter()
                .any(|i| i.values.iter().any(|(a, _)| *a == target))
            || self
                .macros
                .iter()
                .any(|m| m.bindings.iter().any(|b| b.target == target))
    }

    /// Native value pinned for `address` at `song_step` by the covering section instance
    /// (`Instance.values` wins over `Section.values`).
    pub fn section_value_at(&self, address: ParamRef, song_step: u64) -> Option<f32> {
        let (instance, section) = self.instance_at(song_step)?;
        instance
            .values
            .iter()
            .rev()
            .find(|(addr, _)| *addr == address)
            .or_else(|| {
                section
                    .values
                    .iter()
                    .rev()
                    .find(|(addr, _)| *addr == address)
            })
            .map(|(_, value)| *value)
    }

    /// Read the written constant native value at `address`. Optional slots (`Lane.voice.feel`,
    /// `Section.conductor.{tempo,feel}`) return `None` when unset so inheritance falls through.
    pub fn read_param_native(&self, address: ParamRef) -> Option<f32> {
        if let Some((rack_id, param)) = address.as_voice() {
            return self
                .voice_rack(rack_id)?
                .voice_patch()?
                .read_param_native(param);
        }
        match address {
            ParamRef::Out { rack, param } => {
                let out = self.rack_out(rack)?;
                Some(match param {
                    OutParam::Gain => out.gain(),
                    OutParam::Pan => out.pan(),
                })
            }
            ParamRef::Send { rack, target } => {
                let RackRef::Rack(id) = rack else {
                    return None;
                };
                let src = self.rack(id)?;
                if !src.role().can_send() {
                    return None;
                }
                if !self
                    .rack(target)
                    .is_some_and(|r| r.role() == RackRole::Return)
                {
                    return None;
                }
                Some(src.out().send_amount(target).unwrap_or(0.0))
            }
            ParamRef::Effect { device, param } => self.device(device)?.1.native_value(param),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)?
                .modulator(modulator)?
                .kind
                .read_native(param),
            ParamRef::RackModLink { rack, link } => {
                Some(self.rack_ref(rack)?.mod_link(link)?.amount())
            }
            ParamRef::Macro { index } => self.macro_control(index).map(|m| m.value),
            ParamRef::Node { node, param } => self.node(node)?.body.read_param(param),
            ParamRef::Lane { lane, slot } => {
                let l = self.lane(lane)?;
                match slot {
                    VoiceSlotParam::Transpose => Some(f32::from(l.voice.transpose.unwrap_or(0))),
                    VoiceSlotParam::Dynamics => Some(l.voice.dynamics.unwrap_or(1.0)),
                    VoiceSlotParam::Feel => l.voice.feel,
                }
            }
            ParamRef::Placement { placement, slot } => {
                let (_, pl) = self.any_placement(placement)?;
                match slot {
                    VoiceSlotParam::Transpose => Some(f32::from(pl.voice.transpose.unwrap_or(0))),
                    VoiceSlotParam::Dynamics => Some(pl.voice.dynamics.unwrap_or(1.0)),
                    VoiceSlotParam::Feel => pl.voice.feel,
                }
            }
            ParamRef::Song { slot } => Some(match slot {
                ConductorSlotParam::Tempo => self.bpm.as_f32(),
                ConductorSlotParam::Feel => self.feel.unwrap_or(0.0),
            }),
            ParamRef::Section { section, slot } => self.section(section)?.conductor.get_slot(slot),
            ParamRef::Rack { .. }
            | ParamRef::Zone { .. }
            | ParamRef::Module { .. }
            | ParamRef::Cable { .. } => unreachable!(),
        }
    }

    /// True when `address` refers to an existing entity and supported parameter in this project.
    pub fn param_address_exists(&self, address: ParamRef) -> bool {
        match address {
            ParamRef::Rack { rack, .. } => self.voice_rack(rack).is_some(),
            ParamRef::Zone { rack, zone, .. } => self
                .voice_rack(rack)
                .and_then(|r| r.voice_patch()?.zone(zone))
                .is_some(),
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => self
                .voice_rack(rack)
                .and_then(|r| r.voice_patch()?.zone(zone))
                .and_then(|z| z.module(module))
                .is_some_and(|m| m.kind.supports_param(param)),
            ParamRef::Cable { rack, zone, cable } => self
                .voice_rack(rack)
                .and_then(|r| r.voice_patch()?.zone(zone))
                .and_then(|z| {
                    let c = z.cable(cable)?;
                    z.module(c.to_module)
                })
                .is_some(),
            ParamRef::Out { rack, .. } => self.rack_ref(rack).is_some(),
            ParamRef::Send { rack, target } => {
                let RackRef::Rack(id) = rack else {
                    return false;
                };
                self.rack(id).is_some_and(|src| src.role().can_send())
                    && self
                        .rack(target)
                        .is_some_and(|dst| dst.role() == RackRole::Return)
            }
            ParamRef::Effect { device, param } => self
                .device(device)
                .is_some_and(|(_, dev)| dev.supports_param(param)),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .is_some_and(|m| m.kind.supports_param(param)),
            ParamRef::RackModLink { rack, link } => {
                self.rack_ref(rack).and_then(|r| r.mod_link(link)).is_some()
            }
            ParamRef::Macro { index } => self.macro_control(index).is_some(),
            ParamRef::Node { node, param } => self
                .node(node)
                .and_then(|n| n.body.read_param(param))
                .is_some(),
            ParamRef::Lane { lane, .. } => self.lane(lane).is_some(),
            ParamRef::Placement { placement, .. } => self.any_placement(placement).is_some(),
            ParamRef::Song { .. } => true,
            ParamRef::Section { section, .. } => self.section(section).is_some(),
        }
    }

    /// Resolve the authoritative descriptor for an existing project parameter.
    pub fn param_spec(&self, address: ParamRef) -> Option<ParamSpec<'_>> {
        self.param_address_exists(address)
            .then(|| self.param_spec_or_fallback(address))
    }

    /// Detached addresses may still supply static display labels and hints.
    pub fn param_spec_or_fallback(&self, address: ParamRef) -> ParamSpec<'_> {
        let default_override = match address {
            ParamRef::Cable { rack, zone, cable } => {
                let context = self
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .and_then(|z| {
                        let c = z.cable(cable)?;
                        Some(ParamContext::Cable(
                            z.module(c.to_module)?.kind.tag(),
                            c.to_port,
                        ))
                    });
                return ParamSpec::from_address(address, context, None);
            }
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => {
                let kind = self
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .and_then(|zone| zone.module(module))
                    .map(|m| &m.kind);
                let context = match kind {
                    Some(cadence_sound::rack::ModuleKind::Sampler(smp))
                        if param.is_frame_based()
                            || param == cadence_sound::rack::ModuleParam::LoopMode =>
                    {
                        Some(ParamContext::Sampler(smp))
                    }
                    _ => None,
                };
                let default = kind.and_then(|kind| kind.tag().default_kind().read_native(param));
                return ParamSpec::from_address(address, context, default);
            }
            ParamRef::Effect { device, param } => self
                .device(device)
                .and_then(|(_, d)| d.kind.tag().default_device(0).read_normalized(param))
                .map(|n| param.denormalize(n)),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .and_then(|m| m.kind.kind_tag().default_kind().read_native(param)),
            ParamRef::Section { slot, .. } => Some(match slot {
                ConductorSlotParam::Tempo => self.bpm.as_f32(),
                ConductorSlotParam::Feel => self.feel.unwrap_or(0.0),
            }),
            _ => None,
        };
        ParamSpec::from_address(address, None, default_override)
    }

    /// Human-readable display name for any [`EntityRef`] in this project.
    pub fn entity_name(&self, entity: EntityRef) -> String {
        match entity {
            EntityRef::Song => "Song".into(),
            EntityRef::Section(id) => self
                .section(id)
                .map_or_else(|| format!("Section #{id}"), |s| s.name.clone()),
            EntityRef::Instance(id) => self
                .instance(id)
                .and_then(|inst| self.section(inst.section).map(|s| s.name.clone()))
                .unwrap_or_else(|| format!("Instance #{id}")),
            EntityRef::Node(id) => self
                .node(id)
                .map_or_else(|| format!("Node #{id}"), Node::display_name),
            EntityRef::Lane(id) => self
                .lane(id)
                .map_or_else(|| format!("Lane #{id}"), |l| l.name.clone()),
            EntityRef::Placement(id) => self.any_placement(id).map_or_else(
                || format!("Placement #{id}"),
                |(_, pl)| {
                    let nname = self
                        .node(pl.node)
                        .map_or_else(|| format!("Node #{}", pl.node), Node::display_name);
                    format!("{nname} #{id}")
                },
            ),
            EntityRef::Rack(r) => match r {
                RackRef::Master => "Master".into(),
                RackRef::Rack(id) => self
                    .rack(id)
                    .map_or_else(|| format!("Rack #{id}"), |rack| rack.name.clone()),
            },
            EntityRef::Zone { rack, zone } => self
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .map_or_else(|| format!("z{zone}"), |z| z.name().to_string()),
            EntityRef::Module { rack, zone, module } => self
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .and_then(|z| z.module(module))
                .map_or_else(|| format!("m{module}"), |m| m.name.clone()),
            EntityRef::Cable { rack, zone, cable } => self
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .and_then(|z| {
                    let c = z.cable(cable)?;
                    let from = z
                        .module(c.from_module)
                        .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                    let to = z
                        .module(c.to_module)
                        .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                    Some(format!("{from}→{to}.{}", c.to_port.slug()))
                })
                .unwrap_or_else(|| format!("c{cable}")),
            EntityRef::Effect(id) => self
                .device(id)
                .map_or_else(|| format!("FX #{id}"), |(_, d)| d.name.clone()),
            EntityRef::RackMod { rack, modulator } => self
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone()),
            EntityRef::RackModLink { rack, link } => self
                .rack_ref(rack)
                .and_then(|r| {
                    let l = r.mod_link(link)?;
                    let mname = r
                        .modulator(l.from_mod())
                        .map_or_else(|| format!("Mod #{}", l.from_mod()), |m| m.name.clone());
                    Some(format!(
                        "{mname} → {}",
                        self.format_rack_mod_target(rack, l.target())
                    ))
                })
                .unwrap_or_else(|| format!("Link #{link}")),
            EntityRef::Send { rack, target } => format!(
                "{} → {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::Rack(RackRef::Rack(target)))
            ),
            EntityRef::Duck(id) => self
                .ducks
                .iter()
                .find(|d| d.id() == id)
                .map_or_else(|| format!("Duck #{id}"), |d| d.name().to_owned()),
            EntityRef::Modulation(id) => self
                .modulations
                .iter()
                .find(|m| m.id == id)
                .map_or_else(|| format!("Modulation #{id}"), |m| m.name.clone()),
            EntityRef::Macro(index) => {
                let num = usize::from(index) + 1;
                match self.macro_control(index) {
                    Some(mac) => format!("M{num} {}", mac.name),
                    None => format!("M{num}"),
                }
            }
        }
    }

    /// Human-readable short label for a [`RackModTarget`] on `rack`.
    pub fn format_rack_mod_target(&self, rack: RackRef, target: RackModTarget) -> String {
        match target {
            RackModTarget::Out { param } => format!("Out · {}", param.label()),
            RackModTarget::Send { target: dst } => format!(
                "Send → {}",
                self.entity_name(EntityRef::Rack(RackRef::Rack(dst)))
            ),
            RackModTarget::Effect { device, param } => {
                let dev_name = self
                    .rack_ref(rack)
                    .and_then(|r| r.chain.iter().find(|d| d.id == device))
                    .map_or_else(|| format!("FX #{device}"), |d| d.name.clone());
                format!("{dev_name} · {}", param.label())
            }
        }
    }

    /// Human-readable short Voice Rack parameter label using zone/module/cable names.
    pub fn format_voice_param_short(&self, rack: Id, param: InstrumentParam) -> String {
        let patch = self.voice_rack(rack).and_then(Rack::voice_patch);
        let multi_zone = patch.is_some_and(|p| p.zones().len() > 1);
        match param {
            InstrumentParam::Rack { param } => format!("Rack {}", param.label()),
            InstrumentParam::Zone { zone, param } => {
                if multi_zone {
                    let zname = self.entity_name(EntityRef::Zone { rack, zone });
                    format!("{zname} {}", param.label())
                } else {
                    format!("Zone {}", param.label())
                }
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => {
                let mname = self.entity_name(EntityRef::Module { rack, zone, module });
                if multi_zone {
                    let zname = self.entity_name(EntityRef::Zone { rack, zone });
                    format!("{zname}.{mname} {}", param.label())
                } else {
                    format!("{mname} {}", param.label())
                }
            }
            InstrumentParam::Cable { zone, cable } => {
                if patch
                    .and_then(|p| p.zone(zone))
                    .and_then(|z| z.cable(cable))
                    .is_some()
                {
                    self.entity_name(EntityRef::Cable { rack, zone, cable })
                } else {
                    format!("Cable c{cable}")
                }
            }
        }
    }

    /// Canonical human-readable label for any [`ParamRef`] (controls, status messages,
    /// ValueInput headers, and Macro bindings).
    pub fn param_label(&self, address: ParamRef) -> String {
        match address {
            ParamRef::Rack { rack, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Rack(RackRef::Rack(rack))),
                    param.label()
                )
            }
            ParamRef::Zone { rack, zone, param } => format!(
                "{}.{} · {}",
                self.entity_name(EntityRef::Rack(RackRef::Rack(rack))),
                self.entity_name(EntityRef::Zone { rack, zone }),
                param.label()
            ),
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => {
                let rname = self.entity_name(EntityRef::Rack(RackRef::Rack(rack)));
                let mname = self.entity_name(EntityRef::Module { rack, zone, module });
                let multi_zone = self
                    .voice_rack(rack)
                    .and_then(Rack::voice_patch)
                    .is_some_and(|p| p.zones().len() > 1);
                if multi_zone {
                    let zname = self.entity_name(EntityRef::Zone { rack, zone });
                    format!("{rname}.{zname}.{mname} · {}", param.label())
                } else {
                    format!("{rname} · {mname} {}", param.label())
                }
            }
            ParamRef::Cable { rack, zone, cable } => format!(
                "{} · {}",
                self.entity_name(EntityRef::Rack(RackRef::Rack(rack))),
                self.entity_name(EntityRef::Cable { rack, zone, cable })
            ),
            ParamRef::Effect { device, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Effect(device)),
                    param.label()
                )
            }
            ParamRef::Out { rack, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Rack(rack)),
                    param.label()
                )
            }
            ParamRef::Send { rack, target } => self.entity_name(EntityRef::Send { rack, target }),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => format!(
                "{} · {} {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::RackMod { rack, modulator }),
                param.label()
            ),
            ParamRef::RackModLink { rack, link } => format!(
                "{} · {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::RackModLink { rack, link })
            ),
            ParamRef::Macro { index } => self.entity_name(EntityRef::Macro(index)),
            ParamRef::Node { node, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Node(node)),
                    param.label()
                )
            }
            ParamRef::Lane { lane, slot } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Lane(lane)),
                    slot.label()
                )
            }
            ParamRef::Placement { placement, slot } => format!(
                "{} · {}",
                self.entity_name(EntityRef::Placement(placement)),
                slot.label()
            ),
            ParamRef::Song { slot } => format!("Song · {}", slot.label()),
            ParamRef::Section { section, slot } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Section(section)),
                    slot.label()
                )
            }
        }
    }

    /// Context-qualified target label for modulation/links rows and consumer chips (includes
    /// owning Rack prefix for inserts and owning Lane prefix for placements).
    pub fn param_target_label(&self, target: ParamRef) -> String {
        if let Some((rack, vp)) = target.as_voice() {
            let rname = self.entity_name(EntityRef::Rack(RackRef::Rack(rack)));
            return format!("{rname} · {}", self.format_voice_param_short(rack, vp));
        }
        match target {
            ParamRef::Macro { index } => {
                let mname = self.macro_control(index).map_or_else(
                    || super::MacroControl::default_name(index),
                    |m| m.name.clone(),
                );
                format!("M{} {mname}", usize::from(index) + 1)
            }
            ParamRef::Effect { device, param } => {
                let dev_lbl = self.device(device).map_or_else(
                    || format!("FX #{device}"),
                    |(owner, d)| {
                        format!("{} · {}", self.entity_name(EntityRef::Rack(owner)), d.name)
                    },
                );
                format!("{dev_lbl} · {}", param.label())
            }
            ParamRef::Send { rack, target } => format!(
                "{} · Send → {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::Rack(RackRef::Rack(target)))
            ),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => format!(
                "{} · {} · {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::RackMod { rack, modulator }),
                param.label()
            ),
            ParamRef::Placement { placement, slot } => {
                let label = self.any_placement(placement).map_or_else(
                    || format!("Placement #{placement}"),
                    |(lane_id, pl)| {
                        format!(
                            "{} · {} #{placement}",
                            self.entity_name(EntityRef::Lane(lane_id)),
                            self.entity_name(EntityRef::Node(pl.node))
                        )
                    },
                );
                format!("{label} · {}", slot.label())
            }
            other => self.param_label(other),
        }
    }

    /// Normalize a native-unit `value` for `address` into `0.0..=1.0`.
    pub fn normalize_param_native(&self, address: ParamRef, native: f32) -> Option<f32> {
        self.normalize_param_native_with_frames(address, native, 0)
    }

    /// Normalize a native-unit value into `0.0..=1.0` for `address`, supplying `total_frames`
    /// for frame-based `Sampler` parameters.
    pub fn normalize_param_native_with_frames(
        &self,
        address: ParamRef,
        native: f32,
        total_frames: usize,
    ) -> Option<f32> {
        self.param_spec(address)?.normalize(native, total_frames)
    }

    /// Denormalize a normalized `0.0..=1.0` value into native units for `address`.
    pub fn denormalize_param(&self, address: ParamRef, norm: f32) -> Option<f32> {
        self.denormalize_param_with_frames(address, norm, 0)
    }

    /// Denormalize a normalized `0.0..=1.0` value into native units for `address`, supplying
    /// `total_frames` for frame-based `Sampler` parameters.
    pub fn denormalize_param_with_frames(
        &self,
        address: ParamRef,
        norm: f32,
        total_frames: usize,
    ) -> Option<f32> {
        self.param_spec(address)?.denormalize(norm, total_frames)
    }

    /// Sample a direct modulation on the same song clock as score compilation,
    /// retaining sub-step resolution for continuous curves.
    pub fn modulation_at(
        &self,
        address: ParamRef,
        time: f64,
        live_values: &[(ParamRef, f32)],
    ) -> Option<f32> {
        if !time.is_finite() || time < 0.0 {
            return None;
        }
        self.modulation_at_depth(address, time, time.floor() as u64, live_values, 0)
    }

    fn modulation_at_depth(
        &self,
        address: ParamRef,
        time: f64,
        song_step: u64,
        live_values: &[(ParamRef, f32)],
        depth: usize,
    ) -> Option<f32> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let m = self.driver(address)?;
        let scope = self.override_scope_at(song_step);
        self.value_inner_depth(m.node, time, Some(song_step), scope, live_values, depth + 1)
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 1.0))
    }

    /// The last binding in macro application order determines this address.
    pub fn controlling_macro(
        &self,
        address: ParamRef,
    ) -> Option<(&crate::macros::MacroControl, &crate::macros::MacroBinding)> {
        if matches!(address, ParamRef::Macro { .. }) {
            return None;
        }
        self.macros
            .iter()
            .filter_map(|control| {
                let binding = control
                    .bindings
                    .iter()
                    .find(|binding| binding.target == address)?;
                Some((control, binding))
            })
            .max_by_key(|(control, _)| control.index)
    }

    fn macro_fanout_at(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        depth: usize,
    ) -> Option<f32> {
        let (mac, binding) = self.controlling_macro(address)?;
        let x = self.resolve_param_depth(
            ParamRef::Macro { index: mac.index },
            at,
            live_values,
            OutGainMode::Effective,
            0,
            depth + 1,
        )?;
        Some(binding.evaluate(x).clamp(0.0, 1.0))
    }

    /// Resolve dynamic override layers (`live -> direct modulation -> section -> macro`)
    /// into normalized (`0.0..=1.0`) space, returning `None` when `address` is purely static.
    pub fn resolve_dynamic_param_at(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        out_gain: OutGainMode,
        frames: usize,
    ) -> Option<f32> {
        self.resolve_dynamic_param_depth(address, at, live_values, out_gain, frames, 0)
    }

    fn resolve_dynamic_param_depth(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        out_gain: OutGainMode,
        frames: usize,
        depth: usize,
    ) -> Option<f32> {
        match self.dynamic_value_depth(address, at, live_values, out_gain, depth)? {
            DynamicValue::Normalized(norm) => Some(norm.clamp(0.0, 1.0)),
            DynamicValue::Native(native) => self
                .normalize_param_native_with_frames(address, native, frames)
                .map(|v| v.clamp(0.0, 1.0)),
        }
    }

    /// Unified normalized (`0.0..=1.0`) parameter resolution SPOT with explicit time,
    /// `OutGainMode`, and sample frame length.
    pub fn resolve_param_with(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        out_gain: OutGainMode,
        frames: usize,
    ) -> Option<f32> {
        self.resolve_param_depth(address, at, live_values, out_gain, frames, 0)
    }

    fn resolve_param_depth(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        out_gain: OutGainMode,
        frames: usize,
        depth: usize,
    ) -> Option<f32> {
        if let Some(norm) =
            self.resolve_dynamic_param_depth(address, at, live_values, out_gain, frames, depth)
        {
            return Some(norm);
        }
        if let Some((rack_id, param)) = address.as_voice() {
            return self
                .voice_rack(rack_id)?
                .voice_patch()?
                .read_param_normalized(param, frames);
        }
        if let ParamRef::Effect { device, param } = address {
            return self.device(device)?.1.read_normalized(param);
        }
        let native = self.read_param_native(address)?;
        self.normalize_param_native_with_frames(address, native, frames)
    }

    /// Unified normalized (`0.0..=1.0`) parameter resolution SPOT:
    /// `live value -> direct modulation -> section value -> macro fan-out -> written constant`
    /// (composing multiplicative `OutGainScale` `0..=1` with fader trim `0..=2` when a
    /// direct modulation drives `OutParam::Gain`, matching compiled router audio).
    pub fn resolve_param_at(
        &self,
        address: ParamRef,
        song_step: Option<u64>,
        live_values: &[(ParamRef, f32)],
    ) -> Option<f32> {
        self.resolve_param_with(
            address,
            ParamTime::from_step(song_step),
            live_values,
            OutGainMode::Effective,
            0,
        )
    }

    /// Unified native-unit parameter resolution SPOT:
    /// `live value -> direct modulation -> section value -> macro fan-out -> written constant`.
    pub fn resolve_param_native_at(
        &self,
        address: ParamRef,
        song_step: Option<u64>,
        live_values: &[(ParamRef, f32)],
    ) -> Option<f32> {
        self.resolve_dynamic_native_at(address, song_step, live_values)
            .or_else(|| self.read_param_native(address))
    }

    /// Fast effective value resolver for an active node transform parameter during evaluation.
    pub(super) fn effective_node_param(
        &self,
        ctx: &EvalContext<'_>,
        node: Id,
        param: NodeParam,
        written: f32,
    ) -> f32 {
        self.effective_node_param_at(ctx.song_step, ctx.live_values, node, param, written, 0)
    }

    pub(crate) fn effective_node_param_at(
        &self,
        song_step: Option<u64>,
        live_values: &[(ParamRef, f32)],
        node: Id,
        param: NodeParam,
        written: f32,
        depth: usize,
    ) -> f32 {
        match self.dynamic_value_depth(
            ParamRef::Node { node, param },
            ParamTime::from_step(song_step),
            live_values,
            OutGainMode::Effective,
            depth,
        ) {
            Some(DynamicValue::Normalized(norm)) => param.denormalize(norm),
            Some(DynamicValue::Native(native)) => native,
            None => written,
        }
    }

    pub(super) fn cached_signature(
        &self,
        scope: Option<NodeOverrideScope>,
        id: Id,
        memo: &mut EvalMemo,
    ) -> Result<(NodeType, u64)> {
        if let Some(&sig) = memo.signatures.get(&(id, scope)) {
            return Ok(sig);
        }
        let mut sig_memo = HashMap::new();
        let sig = self.signature_in(id, scope, 0, &mut HashSet::new(), &mut sig_memo)?;
        for ((nid, _), s) in sig_memo {
            memo.signatures.entry((nid, scope)).or_insert(s);
        }
        memo.signatures.insert((id, scope), sig);
        Ok(sig)
    }

    pub(super) fn cached_node_type(
        &self,
        scope: Option<NodeOverrideScope>,
        id: Id,
        memo: &mut EvalMemo,
    ) -> Result<NodeType> {
        Ok(self.cached_signature(scope, id, memo)?.0)
    }

    pub(super) fn cached_node_period(
        &self,
        scope: Option<NodeOverrideScope>,
        id: Id,
        memo: &mut EvalMemo,
    ) -> Result<u64> {
        Ok(self.cached_signature(scope, id, memo)?.1)
    }

    /// Evaluate any node at integer `time` in the project's definition context.
    pub fn evaluate_node(&self, id: Id, time: i64) -> Result<NodeValue> {
        self.node_type(id)?;
        self.evaluate_inner(&self.definition_context(), id, time, 0)
    }

    /// Evaluate any node at integer `time` under an explicit [`EvalContext`] (honoring key,
    /// harmony, song step, scoped `node_overrides`, and live parameter values).
    pub fn evaluate_node_in(&self, ctx: &EvalContext<'_>, id: Id, time: i64) -> Result<NodeValue> {
        self.node_type_in(id, ctx.override_scope)?;
        self.evaluate_inner(ctx, id, time, 0)
    }

    pub(super) fn evaluate_inner(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
    ) -> Result<NodeValue> {
        self.evaluate_memoized(ctx, id, time, depth, &mut EvalMemo::default())
    }

    pub(super) fn evaluate_memoized(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
        memo: &mut EvalMemo,
    ) -> Result<NodeValue> {
        ensure!(
            depth < MAX_DEPTH,
            "Node evaluation exceeds dependency bound"
        );
        let (id, _) = self.resolve_node_override(ctx.override_scope, id);
        let key = (id, time, ctx.song_step, ctx.override_scope);
        if let Some(value) = memo.node_values.get(&key) {
            return Ok(value.clone());
        }
        let ntype = self.cached_node_type(ctx.override_scope, id, memo)?;
        if ntype == NodeType::Notes {
            let mut buf = Vec::with_capacity(4);
            self.evaluate_notes_events_memoized(ctx, id, time, depth, memo, &mut buf)?;
            if buf.len() > 1 {
                buf.sort_by(|a, b| a.offset.total_cmp(&b.offset));
            }
            let events: Vec<NoteEvent> = buf
                .into_iter()
                .map(|e| {
                    let mut ev = e.event;
                    ev.set_offset_clamped(e.offset);
                    ev
                })
                .collect();
            let value = NodeValue::Notes(events);
            if depth > 0 {
                memo.node_values.insert(key, value.clone());
            }
            return Ok(value);
        }
        if matches!(ntype, NodeType::Values(_)) {
            let value = NodeValue::Value(self.value_inner_in(
                id,
                time as f64,
                ctx.song_step,
                ctx.override_scope,
                ctx.live_values,
            )?);
            if depth > 0 {
                memo.node_values.insert(key, value.clone());
            }
            return Ok(value);
        }
        // Rhythm-typed evaluation.
        let node = self
            .node(id)
            .with_context(|| format!("Missing node {id}"))?;
        let value = match &node.body {
            NodeBody::Rhythm { steps } => {
                ensure!(!steps.is_empty(), "Empty rhythm source");
                NodeValue::Rhythm(steps[time.rem_euclid(steps.len() as i64) as usize])
            }
            NodeBody::Euclidean {
                pulses,
                steps,
                rotation,
            } => NodeValue::Rhythm(music::euclidean_hit(*pulses, *steps, *rotation, time)),
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() {
                    self.evaluate_memoized(ctx, *main, time, depth + 1, memo)?
                } else {
                    match op {
                        TransformOp::TimeScale { num, den } => {
                            let n = i128::from((*num).max(1));
                            let d = i128::from((*den).max(1));
                            let t = i128::from(time);
                            let first = (t * n + d - 1).div_euclid(d) as i64;
                            let last = ((t + 1) * n - 1).div_euclid(d) as i64;
                            let mut active = false;
                            for st in first..=last {
                                if self
                                    .evaluate_memoized(ctx, *main, st, depth + 1, memo)?
                                    .active()
                                {
                                    active = true;
                                    break;
                                }
                            }
                            NodeValue::Rhythm(active)
                        }
                        TransformOp::Shift { steps } => {
                            let s = self
                                .effective_node_param(ctx, id, NodeParam::ShiftSteps, *steps as f32)
                                .round() as i32;
                            self.evaluate_memoized(
                                ctx,
                                *main,
                                time - i64::from(s),
                                depth + 1,
                                memo,
                            )?
                        }
                        TransformOp::Reverse => {
                            let period =
                                self.cached_node_period(ctx.override_scope, *main, memo)?;
                            let rev = reverse_step_i64(time, period);
                            self.evaluate_memoized(ctx, *main, rev, depth + 1, memo)?
                        }
                        TransformOp::Chance { probability, seed } => {
                            let prob = self
                                .effective_node_param(ctx, id, NodeParam::ChanceProb, *probability)
                                .clamp(0.0, 1.0);
                            let keep = cadence_eval::evaluate::det_hash(*seed, id, time, 0) < prob;
                            let active = self
                                .evaluate_memoized(ctx, *main, time, depth + 1, memo)?
                                .active();
                            NodeValue::Rhythm(active && keep)
                        }
                        TransformOp::Every { interval } => {
                            let alt = *side
                                .first()
                                .context("Every transform requires an alternative side node")?;
                            let target = self.resolve_every_target_memoized(
                                ctx.override_scope,
                                *interval,
                                *main,
                                alt,
                                time,
                                memo,
                            )?;
                            self.evaluate_memoized(ctx, target, time, depth + 1, memo)?
                        }
                        TransformOp::Concat => {
                            let (chosen, rem) = self.resolve_concat_step_memoized(
                                ctx.override_scope,
                                *main,
                                side,
                                time,
                                memo,
                            )?;
                            self.evaluate_memoized(ctx, chosen, rem, depth + 1, memo)?
                        }
                        TransformOp::Stack => {
                            let mut any = self
                                .evaluate_memoized(ctx, *main, time, depth + 1, memo)?
                                .active();
                            if !any {
                                for &s in side {
                                    if self
                                        .evaluate_memoized(ctx, s, time, depth + 1, memo)?
                                        .active()
                                    {
                                        any = true;
                                        break;
                                    }
                                }
                            }
                            NodeValue::Rhythm(any)
                        }
                        _ => bail!("Expected a Rhythm transform"),
                    }
                }
            }
            _ => bail!("Expected a Rhythm node"),
        };
        if depth > 0 {
            memo.node_values.insert(key, value.clone());
        }
        Ok(value)
    }

    pub fn value_at(&self, id: Id, time: f64) -> Result<f32> {
        ensure!(time.is_finite(), "Value-query time must be finite");
        ensure!(
            matches!(self.node_type(id)?, NodeType::Values(_)),
            "Expected a value node"
        );
        self.value_inner(id, time)
    }

    pub(crate) fn value_inner(&self, id: Id, time: f64) -> Result<f32> {
        self.value_inner_depth(id, time, None, None, &[], 0)
    }

    pub(crate) fn value_inner_at(
        &self,
        id: Id,
        time: f64,
        song_step: Option<u64>,
        live_values: &[(ParamRef, f32)],
    ) -> Result<f32> {
        let scope = song_step.and_then(|s| self.override_scope_at(s));
        self.value_inner_depth(id, time, song_step, scope, live_values, 0)
    }

    pub(crate) fn value_inner_in(
        &self,
        id: Id,
        time: f64,
        song_step: Option<u64>,
        scope: Option<NodeOverrideScope>,
        live_values: &[(ParamRef, f32)],
    ) -> Result<f32> {
        self.value_inner_depth(id, time, song_step, scope, live_values, 0)
    }

    fn value_inner_depth(
        &self,
        id: Id,
        time: f64,
        song_step: Option<u64>,
        scope: Option<NodeOverrideScope>,
        live_values: &[(ParamRef, f32)],
        depth: usize,
    ) -> Result<f32> {
        ensure!(depth < MAX_DEPTH, "Node depth exceeds {MAX_DEPTH}");
        let (id, _) = self.resolve_node_override(scope, id);
        let node = self.node(id).context("Value source is missing")?;
        match &node.body {
            NodeBody::Values {
                period,
                mode,
                points,
                ..
            } => eval_value_points(*period, *mode, points, time).context("Value node is empty"),
            NodeBody::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => {
                ensure!(*period > 0, "Seed period is zero");
                let index = time.floor().rem_euclid(f64::from(*period)) as u64;
                let v = cadence_eval::evaluate::splitmix64(
                    seed.wrapping_add(index.wrapping_mul(cadence_eval::evaluate::GOLDEN_RATIO_64)),
                );
                let value = *min + (*max - *min) * ((v >> 40) as f32 / 16_777_215.0);
                Ok(if *unit == ValueUnit::Degrees {
                    value.round()
                } else {
                    value
                })
            }
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() {
                    return self.value_inner_depth(
                        *main,
                        time,
                        song_step,
                        scope,
                        live_values,
                        depth + 1,
                    );
                }
                match op {
                    TransformOp::Shift { steps } => {
                        let effective_steps = self
                            .effective_node_param_at(
                                song_step,
                                live_values,
                                id,
                                NodeParam::ShiftSteps,
                                *steps as f32,
                                depth + 1,
                            )
                            .round();
                        self.value_inner_depth(
                            *main,
                            time - f64::from(effective_steps),
                            song_step,
                            scope,
                            live_values,
                            depth + 1,
                        )
                    }
                    TransformOp::TimeScale { num, den } => self.value_inner_depth(
                        *main,
                        timescale_time_f64(time, *num, *den),
                        song_step,
                        scope,
                        live_values,
                        depth + 1,
                    ),
                    TransformOp::Reverse => {
                        let period = self.node_period_in(*main, scope)?;
                        let is_ramp = self.value_mode_in(*main, scope)? == ValueMode::Ramp;
                        self.value_inner_depth(
                            *main,
                            reverse_time_f64(time, period, is_ramp),
                            song_step,
                            scope,
                            live_values,
                            depth + 1,
                        )
                    }
                    TransformOp::Every { interval } => {
                        let alt = *side
                            .first()
                            .context("Every transform requires an alternative side node")?;
                        let target = self.resolve_every_target_in(
                            scope,
                            *interval,
                            *main,
                            alt,
                            time.floor() as i64,
                        )?;
                        self.value_inner_depth(
                            target,
                            time,
                            song_step,
                            scope,
                            live_values,
                            depth + 1,
                        )
                    }
                    TransformOp::Concat => {
                        let (chosen, rem) =
                            self.resolve_concat_time_in(scope, *main, side, time)?;
                        self.value_inner_depth(
                            chosen,
                            rem,
                            song_step,
                            scope,
                            live_values,
                            depth + 1,
                        )
                    }
                    _ => bail!("Expected a value node"),
                }
            }
            _ => bail!("Expected a value node"),
        }
    }

    pub fn preview_node(&self, id: Id, start: i64, len: usize) -> Result<Vec<PreviewStep>> {
        ensure!(
            len <= MAX_LITERAL_STEPS,
            "Preview range exceeds {MAX_LITERAL_STEPS} steps"
        );
        self.node_type(id)?;
        let ctx = self.definition_context();
        (0..len)
            .map(|i| {
                let time = start
                    .checked_add(i as i64)
                    .context("Preview clock overflow")?;
                Ok(PreviewStep {
                    time,
                    value: self.evaluate_inner(&ctx, id, time, 0)?,
                })
            })
            .collect()
    }

    pub fn preview_notes(&self, id: Id, start: i64, count: usize) -> Result<Vec<Vec<NoteEvent>>> {
        ensure!(
            self.node_type(id)? == NodeType::Notes,
            "Expected Notes material"
        );
        self.preview_node(id, start, count)?
            .into_iter()
            .map(|p| match p.value {
                NodeValue::Notes(events) => Ok(events),
                _ => bail!("Expected Notes"),
            })
            .collect()
    }

    pub fn resolve_placement(&self, id: Id, local_step: u32) -> Result<PlacementSample> {
        self.resolve_placement_with_flags(id, local_step, &LiveFlags::default())
    }

    pub fn resolve_placement_with_flags(
        &self,
        id: Id,
        local_step: u32,
        flags: &LiveFlags,
    ) -> Result<PlacementSample> {
        let block = self.block(id, None).context("Placement does not exist")?;
        let lane = self.lane(block.lane).context("Lane is missing")?;
        let place = block.as_play().context("Block is explicit silence")?;
        ensure!(
            self.node_type(place.node)? == NodeType::Notes,
            "Placement node is not Notes"
        );
        let sheets = self.sheets();
        self.sample_placement_step(
            &sheets,
            lane,
            place,
            block.home.instance(),
            local_step,
            flags,
        )
    }

    /// Resolve every in-bounds step of a block (on Song, Section, or Instance sheet)
    /// into [`PlacementSample`]s using [`Project::block`] as the single source of truth.
    pub fn resolve_block_with_flags(
        &self,
        block_id: Id,
        view_instance: Option<Id>,
        flags: &LiveFlags,
    ) -> Result<Vec<PlacementSample>> {
        let block = self
            .block(block_id, view_instance)
            .context("Block does not exist")?;
        let Some(place) = block.as_play() else {
            return Ok(Vec::new());
        };
        let lane = self.lane(block.lane).context("Lane is missing")?;
        ensure!(
            self.node_type(place.node)? == NodeType::Notes,
            "Placement node is not Notes"
        );
        let sheets = self.sheets();
        let song_steps = self.arrangement_steps() as i64;
        let owner = block.home.instance();
        let mut samples = Vec::with_capacity(place.length_steps as usize);
        for local_step in 0..place.length_steps {
            let song_step_i64 = i64::from(place.start_step) + i64::from(local_step);
            if song_step_i64 < 0 || song_step_i64 >= song_steps {
                continue;
            }
            samples
                .push(self.sample_placement_step(&sheets, lane, place, owner, local_step, flags)?);
        }
        Ok(samples)
    }

    fn sample_placement_step(
        &self,
        sheets: &super::sheets::Sheets<'_>,
        lane: &Lane,
        place: &Placement,
        sheet_owner: Option<InstanceAt>,
        local_step: u32,
        flags: &LiveFlags,
    ) -> Result<PlacementSample> {
        ensure!(
            local_step < place.length_steps,
            "Step is outside this placement"
        );
        let song_step_i64 = i64::from(place.start_step) + i64::from(local_step);
        let song_step = u32::try_from(song_step_i64)
            .ok()
            .context("Placement step falls outside song clock")?;
        let pattern_time = place.pattern_time(song_step_i64);
        let prev_visible = match sheets.at(lane.id, u64::from(song_step)) {
            Some(played)
                if played.instance == sheet_owner
                    && played.as_play().is_some_and(|p| p.id == place.id) =>
            {
                song_step > played.from
            }
            _ => local_step > 0 && song_step > 0,
        };
        let mut sounding = Vec::with_capacity(4);
        self.sounding_events(
            lane,
            place.node,
            place.context,
            Some(place.id),
            &place.voice,
            song_step % 2 == 1,
            super::compile::placement_step_source(place, sheet_owner, song_step),
            prev_visible
                .then(|| super::compile::placement_step_source(place, sheet_owner, song_step - 1)),
            &[],
            &mut sounding,
        )?;
        let local_exception = place.exceptions.iter().any(|o| o.step == local_step);
        let events: Vec<NoteEvent> = sounding
            .into_iter()
            .map(|s| {
                let mut ev = s.event;
                ev.set_offset_clamped(s.offset);
                ev
            })
            .collect();
        let eligible = !events.is_empty() && flags.lane_enabled(lane.id);
        Ok(PlacementSample {
            lane: lane.id,
            placement: place.id,
            node: place.node,
            rack: lane.rack,
            song_step,
            pattern_time,
            events,
            eligible,
            local_exception,
        })
    }

    pub(crate) fn resolve_every_target_in(
        &self,
        scope: Option<NodeOverrideScope>,
        interval: u16,
        base: Id,
        alt: Id,
        step_time: i64,
    ) -> Result<Id> {
        let period = self.node_period_in(base, scope)? as i64;
        Ok(every_target_for_period(
            interval, base, alt, period, step_time,
        ))
    }

    pub(super) fn resolve_every_target_memoized(
        &self,
        scope: Option<NodeOverrideScope>,
        interval: u16,
        base: Id,
        alt: Id,
        step_time: i64,
        memo: &mut EvalMemo,
    ) -> Result<Id> {
        let period = self.cached_node_period(scope, base, memo)? as i64;
        Ok(every_target_for_period(
            interval, base, alt, period, step_time,
        ))
    }

    pub(super) fn resolve_concat_step_memoized(
        &self,
        scope: Option<NodeOverrideScope>,
        main: Id,
        side: &[Id],
        time: i64,
        memo: &mut EvalMemo,
    ) -> Result<(Id, i64)> {
        let mut periods = Vec::with_capacity(1 + side.len());
        let mut total = 0i64;
        for id in std::iter::once(main).chain(side.iter().copied()) {
            let p = self.cached_node_period(scope, id, memo)? as i64;
            periods.push((id, p));
            total += p;
        }
        let mut rem = time.rem_euclid(total.max(1));
        for (id, p) in periods {
            if rem < p {
                return Ok((id, rem));
            }
            rem -= p;
        }
        Ok((main, rem))
    }

    pub(crate) fn resolve_concat_time_in(
        &self,
        scope: Option<NodeOverrideScope>,
        main: Id,
        side: &[Id],
        time: f64,
    ) -> Result<(Id, f64)> {
        let mut periods = Vec::with_capacity(1 + side.len());
        let mut total = 0.0_f64;
        for id in std::iter::once(main).chain(side.iter().copied()) {
            let p = self.node_period_in(id, scope)? as f64;
            periods.push((id, p));
            total += p;
        }
        let mut rem = time.rem_euclid(total.max(1.0));
        for (id, p) in periods {
            if rem < p {
                return Ok((id, rem));
            }
            rem -= p;
        }
        Ok((main, rem))
    }

    /// Map an integer clock `time` onto every child `(child_id, child_time)` of a `Concat` node.
    pub(super) fn concat_child_times_in(
        &self,
        scope: Option<NodeOverrideScope>,
        main: Id,
        side: &[Id],
        time: i64,
    ) -> Result<Vec<(Id, i64)>> {
        let count = 1 + side.len();
        let mut periods = Vec::with_capacity(count);
        let mut total = 0i64;
        for child in std::iter::once(main).chain(side.iter().copied()) {
            let p = self.node_period_in(child, scope)? as i64;
            periods.push((child, p));
            total += p;
        }
        let rem = time.rem_euclid(total.max(1));
        let mut acc = 0i64;
        let mut out = Vec::with_capacity(count);
        for (child, p) in periods {
            let child_time = if rem >= acc && rem < acc + p {
                rem - acc
            } else {
                time - acc
            };
            acc += p;
            out.push((child, child_time));
        }
        Ok(out)
    }

    /// Visit every incoming pointer to a node across placements (Song/Section/Instance),
    /// launch slots, other nodes (`main`/`side`/`base`), conductor harmony (Song/Section/Instance),
    /// modulations, filter envelope sources, and cycle launch boundaries.
    fn for_each_pointer_until(
        &self,
        mut visit: impl FnMut(Id, &'static str, Id, &str) -> std::ops::ControlFlow<()>,
    ) {
        use std::ops::ControlFlow;
        for lane in &self.lanes {
            for placement in &lane.placements {
                if let ControlFlow::Break(()) =
                    visit(placement.node, "placement", placement.id, &lane.name)
                {
                    return;
                }
            }
            for entry in &lane.launch {
                if let ControlFlow::Break(()) = visit(entry.node, "launch", lane.id, &lane.name) {
                    return;
                }
            }
        }
        for section in &self.sections {
            if let Some(harmony) = section.conductor.harmony {
                if let ControlFlow::Break(()) = visit(harmony, "section", section.id, &section.name)
                {
                    return;
                }
            }
            for &(_, replacement) in &section.node_overrides {
                if let ControlFlow::Break(()) =
                    visit(replacement, "section", section.id, &section.name)
                {
                    return;
                }
            }
            for item in &section.items {
                if let Some(placement) = item.as_play() {
                    if let ControlFlow::Break(()) =
                        visit(placement.node, "placement", placement.id, &section.name)
                    {
                        return;
                    }
                }
            }
        }
        for instance in &self.instances {
            let sec_name = self
                .section(instance.section)
                .map_or("Instance", |s| s.name.as_str());
            if let Some(harmony) = instance.conductor.harmony {
                if let ControlFlow::Break(()) = visit(harmony, "instance", instance.id, sec_name) {
                    return;
                }
            }
            for &(_, replacement) in &instance.node_overrides {
                if let ControlFlow::Break(()) =
                    visit(replacement, "instance", instance.id, sec_name)
                {
                    return;
                }
            }
            for item in &instance.overrides {
                if let Some(placement) = item.as_play() {
                    if let ControlFlow::Break(()) =
                        visit(placement.node, "placement", placement.id, sec_name)
                    {
                        return;
                    }
                }
            }
        }
        for node in &self.nodes {
            let label = node.display_name();
            for source in node.body.sources() {
                if let ControlFlow::Break(()) = visit(source, "node", node.id, &label) {
                    return;
                }
            }
        }
        if let Some(harmony) = self.harmony {
            if let ControlFlow::Break(()) = visit(harmony, "song", 0, "Song harmony") {
                return;
            }
        }
        for modulation in &self.modulations {
            if let ControlFlow::Break(()) = visit(
                modulation.node,
                "modulation",
                modulation.id,
                &modulation.name,
            ) {
                return;
            }
        }
        for dev in self.all_effects() {
            if let EffectKind::Filter(patch) = dev.kind {
                if let Some(node) = patch.env_node_id {
                    if let ControlFlow::Break(()) = visit(node, "effect", dev.id, &dev.name) {
                        return;
                    }
                }
            }
        }
        if let Boundary::Cycle { node } = self.timing.launch {
            let _ = visit(node, "timing", 0, "Launch cycle");
        }
    }

    fn for_each_pointer(&self, mut visit: impl FnMut(Id, &'static str, Id, &str)) {
        self.for_each_pointer_until(|node, kind, id, name| {
            visit(node, kind, id, name);
            std::ops::ControlFlow::Continue(())
        });
    }

    /// Live incoming pointer count for every referenced node (nodes with 0 pointers are absent).
    pub fn pointer_counts(&self) -> HashMap<Id, usize> {
        let mut counts = HashMap::new();
        self.for_each_pointer(|node, _, _, _| *counts.entry(node).or_insert(0) += 1);
        counts
    }

    /// True when `id` is unnamed and has at most one incoming pointer, so it renders inline
    /// inside its single consumer rather than appearing in the Bank or top-level Graph columns.
    pub fn is_inline_node(&self, id: Id) -> bool {
        if !self.node(id).is_some_and(|n| !n.is_named()) {
            return false;
        }
        let mut count = 0usize;
        self.for_each_pointer_until(|node, _, _, _| {
            if node == id {
                count += 1;
                if count > 1 {
                    return std::ops::ControlFlow::Break(());
                }
            }
            std::ops::ControlFlow::Continue(())
        });
        count <= 1
    }

    /// Every consumer pointing at `id`.
    pub fn consumers(&self, id: Id) -> Vec<Consumer> {
        let mut consumers = Vec::new();
        self.for_each_pointer(|node, kind, consumer_id, name| {
            if node == id {
                consumers.push(Consumer {
                    kind: kind.into(),
                    id: consumer_id,
                    name: name.into(),
                });
            }
        });
        consumers
    }

    /// The main-input chain ending at `id`, ordered from root source to `id`.
    pub fn chain(&self, id: Id) -> Vec<Id> {
        let mut chain = Vec::new();
        let mut current = Some(id);
        while let Some(node_id) = current {
            if chain.contains(&node_id) {
                break;
            }
            let Some(found) = self.node(node_id) else {
                break;
            };
            chain.push(node_id);
            current = found.body.main_source();
        }
        chain.reverse();
        chain
    }

    /// True when `candidate` reaches `ancestor` through its upstream node inputs, at any depth.
    pub fn derives_from(&self, candidate: Id, ancestor: Id) -> bool {
        candidate != ancestor && self.contains_material(candidate, ancestor, None)
    }

    /// Membership includes the output itself, the authored input ports and
    /// their replacements in the selected section or visit.
    pub fn contains_material(
        &self,
        output: Id,
        needle: Id,
        scope: Option<NodeOverrideScope>,
    ) -> bool {
        if output == needle {
            return true;
        }
        let mut pending = vec![output];
        let mut seen = HashSet::new();
        while let Some(authored) = pending.pop() {
            let (effective, _) = self.resolve_node_override(scope, authored);
            if authored == needle || effective == needle {
                return true;
            }
            if seen.insert(effective) {
                if let Some(node) = self.node(effective) {
                    pending.extend(node.body.source_ids());
                }
            }
        }
        false
    }

    /// What the chain under `id` inherits from the surrounding conductor/voice context.
    /// Active (non-bypassed) `Follow` opts out of inherited harmony; active `Swing` opts out
    /// of inherited feel. Bypassed `Follow`/`Swing` does NOT opt out.
    pub fn inheritance(&self, id: Id) -> Inheritance {
        self.inheritance_in(id, None)
    }
}

/// Traversal policy for [`Project::visit_note_dag_in`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DagWalkOptions {
    /// Invoke the visitor for bypassed bypassable stages (still descending only into `main`).
    pub include_bypassed: bool,
    /// Descend into all side inputs (`Value` / `Rhythm` / `Control` curves) in addition to Note branches.
    pub follow_all_sides: bool,
}

impl DagWalkOptions {
    /// Active Note-stage traversal: skip bypassed bypassable stages and descend into `main` plus
    /// Note branches (`Every`, `Concat`, `Stack`).
    pub const ACTIVE_NOTE_STAGES: Self = Self {
        include_bypassed: false,
        follow_all_sides: false,
    };

    /// Full active-subgraph traversal: skip bypassed bypassable stages and descend into `main`
    /// plus every side input.
    pub const ACTIVE_FULL_SUBGRAPH: Self = Self {
        include_bypassed: false,
        follow_all_sides: true,
    };
}

impl Project {
    /// Canonical scope-aware DFS traversal over reachable material stages in deterministic
    /// main-before-side order, honoring `resolve_node_override`, bypassable stage skipping,
    /// `Variation` bases, and branch inputs.
    ///
    /// Returns `true` if `visit` requested early stop via `ControlFlow::Break(())`.
    pub fn visit_note_dag_in(
        &self,
        roots: impl IntoIterator<Item = Id>,
        scope: Option<NodeOverrideScope>,
        options: DagWalkOptions,
        mut visit: impl FnMut(&Node) -> std::ops::ControlFlow<()>,
    ) -> bool {
        let mut pending: Vec<Id> = roots.into_iter().collect();
        pending.reverse();
        let mut seen = HashSet::new();
        while let Some(raw_id) = pending.pop() {
            let (node_id, _) = self.resolve_node_override(scope, raw_id);
            if !seen.insert(node_id) {
                continue;
            }
            let Some(node) = self.node(node_id) else {
                continue;
            };
            match &node.body {
                NodeBody::Apply {
                    op,
                    bypassed,
                    main,
                    side,
                } => {
                    if *bypassed && op.can_bypass() {
                        if options.include_bypassed && visit(node).is_break() {
                            return true;
                        }
                        pending.push(*main);
                        continue;
                    }
                    if visit(node).is_break() {
                        return true;
                    }
                    let follow_sides = options.follow_all_sides
                        || matches!(
                            op,
                            TransformOp::Every { .. } | TransformOp::Concat | TransformOp::Stack
                        );
                    if follow_sides {
                        for &s in side.iter().rev() {
                            pending.push(s);
                        }
                    }
                    if options.follow_all_sides
                        || !matches!(op, TransformOp::NotesFromValues { .. })
                    {
                        pending.push(*main);
                    }
                }
                NodeBody::Variation { base, .. } => {
                    if visit(node).is_break() {
                        return true;
                    }
                    pending.push(*base);
                }
                _ => {
                    if visit(node).is_break() {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// What the chain under `id` inherits in `scope` (honoring scoped `node_overrides`).
    pub fn inheritance_in(&self, id: Id, scope: Option<NodeOverrideScope>) -> Inheritance {
        let mut inherits = Inheritance {
            harmony: true,
            feel: true,
        };
        self.visit_note_dag_in(
            std::iter::once(id),
            scope,
            DagWalkOptions::ACTIVE_NOTE_STAGES,
            |node| {
                if let NodeBody::Apply { op, .. } = &node.body {
                    match op {
                        TransformOp::Follow => inherits.harmony = false,
                        TransformOp::Swing { .. } => inherits.feel = false,
                        _ => {}
                    }
                }
                if !inherits.harmony && !inherits.feel {
                    std::ops::ControlFlow::Break(())
                } else {
                    std::ops::ControlFlow::Continue(())
                }
            },
        );
        inherits
    }

    /// True when the chain under `id` plays any degree-pitched note (which follows key and harmony).
    pub fn plays_degree_notes(&self, id: Id) -> bool {
        self.plays_degree_notes_in(id, None)
    }

    /// True when the chain under `id` in `scope` plays any degree-pitched note.
    pub fn plays_degree_notes_in(&self, id: Id, scope: Option<NodeOverrideScope>) -> bool {
        let has_degree = |events: &[NoteEvent]| {
            events.iter().any(|ev| {
                !ev.pitch.is_absolute() || ev.chord().iter().any(|t| !t.pitch.is_absolute())
            })
        };
        self.visit_note_dag_in(
            std::iter::once(id),
            scope,
            DagWalkOptions::ACTIVE_NOTE_STAGES,
            |node| match &node.body {
                NodeBody::Notes { events, .. } if has_degree(events) => {
                    std::ops::ControlFlow::Break(())
                }
                NodeBody::Variation { changes, .. }
                    if changes.iter().any(|c| has_degree(&c.events)) =>
                {
                    std::ops::ControlFlow::Break(())
                }
                NodeBody::Apply {
                    op: TransformOp::NotesFromValues { .. },
                    ..
                } => std::ops::ControlFlow::Break(()),
                _ => std::ops::ControlFlow::Continue(()),
            },
        )
    }

    /// Extract a literal `Rhythm` node from a `Notes` node (source or derived).
    pub fn extract_rhythm(&self, source: Id, id: Id, name: Option<String>) -> Result<Node> {
        let node = self.node(source).context("Node missing")?;
        ensure!(
            self.node_type(source)? == NodeType::Notes,
            "Extract rhythm requires a Notes node"
        );
        let steps: Vec<bool> = match &node.body {
            NodeBody::Notes {
                length_steps,
                events,
            } => {
                let mut hits = vec![false; *length_steps as usize];
                for ev in events {
                    if let Some(slot) = hits.get_mut(ev.step as usize) {
                        *slot = true;
                    }
                }
                hits
            }
            _ => {
                let len = self.editor_period(source)?;
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(&len),
                    "Node period exceeds {MAX_LITERAL_STEPS} steps"
                );
                let ctx = self.definition_context();
                let mut buf = Vec::with_capacity(4);
                let mut hits = Vec::with_capacity(len);
                for t in 0..len {
                    buf.clear();
                    self.evaluate_notes_events_into(&ctx, source, t as i64, &mut buf)?;
                    hits.push(!buf.is_empty());
                }
                hits
            }
        };
        Ok(Node {
            id,
            name: name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            body: NodeBody::Rhythm { steps },
        })
    }

    /// Extract a literal `Values(Degrees)` (`Hold`) melodic contour from a `Notes` node.
    pub fn extract_contour(&self, source: Id, id: Id, name: Option<String>) -> Result<Node> {
        let node = self.node(source).context("Node missing")?;
        ensure!(
            self.node_type(source)? == NodeType::Notes,
            "Extract contour requires a Notes node"
        );
        let pitch_offset = |pitch: music::Pitch| -> f32 {
            let degree = match pitch {
                music::Pitch::Degree { degree, .. } => degree,
                music::Pitch::Midi(midi) => self.midi_to_degree(midi).0,
            };
            f32::from(
                (degree - 1).clamp(*super::DEGREE_OFFSET.start(), *super::DEGREE_OFFSET.end()),
            )
        };
        let mut points: Vec<ValuePoint> = Vec::new();
        let period = match &node.body {
            NodeBody::Notes {
                length_steps,
                events,
            } => {
                for step in 0..*length_steps {
                    if let Some(ev) = events
                        .iter()
                        .filter(|e| e.step == step)
                        .min_by(|a, b| a.offset().total_cmp(&b.offset()))
                    {
                        let val = pitch_offset(ev.pitch);
                        if points.last().is_none_or(|prev| prev.value != val) {
                            points.push(ValuePoint { step, value: val });
                        }
                    }
                }
                *length_steps
            }
            _ => {
                let len = self.editor_period(source)?;
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(&len),
                    "Node period exceeds {MAX_LITERAL_STEPS} steps"
                );
                let ctx = self.definition_context();
                let mut buf = Vec::with_capacity(4);
                for t in 0..len {
                    buf.clear();
                    self.evaluate_notes_events_into(&ctx, source, t as i64, &mut buf)?;
                    if let Some(ev) = buf.iter().min_by(|a, b| a.offset.total_cmp(&b.offset)) {
                        let val = pitch_offset(ev.event.pitch);
                        if points.last().is_none_or(|prev| prev.value != val) {
                            points.push(ValuePoint {
                                step: t as u32,
                                value: val,
                            });
                        }
                    }
                }
                len as u32
            }
        };
        if points.is_empty() {
            points.push(ValuePoint {
                step: 0,
                value: 0.0,
            });
        }
        Ok(Node {
            id,
            name: name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            body: NodeBody::Values {
                unit: ValueUnit::Degrees,
                period,
                mode: ValueMode::Hold,
                points,
            },
        })
    }

    pub fn pitch_midi(&self, degree: i16, accidental: i8, semitones: i32) -> u8 {
        music::pitch_midi(self.root_midi, &self.scale, degree, accidental, semitones)
    }

    pub fn midi_to_degree(&self, midi: u8) -> (i16, i8) {
        music::midi_to_degree(self.root_midi, &self.scale, midi, 0)
    }

    /// The MIDI note `pitch` sounds in the project key.
    pub fn midi_of(&self, pitch: music::Pitch) -> u8 {
        pitch.midi(self.root_midi, self.scale.as_slice())
    }

    pub(super) fn transpose_event(
        &self,
        ctx: &EvalContext<'_>,
        event: &mut NoteEvent,
        semitones: i16,
    ) {
        if semitones == 0 {
            return;
        }
        let moved =
            |pitch: music::Pitch| pitch.transposed(i32::from(semitones), ctx.root_midi, ctx.scale);
        event.pitch = moved(event.pitch);
        for tone in event.chord_tones_mut() {
            tone.pitch = moved(tone.pitch);
        }
    }

    /// Invert the harmony and voice transposition used by playback. Absolute
    /// pitches (including kit pads) bypass both operations.
    pub fn recorded_pitch(
        &self,
        ctx: &EvalContext<'_>,
        reader: Option<(&Lane, &Placement)>,
        midi: u8,
    ) -> Result<music::Pitch> {
        let transpose = reader.map_or(0, |(lane, place)| {
            self.voice_transpose(ctx, lane, Some(place.id), &place.voice)
        });
        // The source degree can lie outside MIDI range before the voice transposes it.
        let (degree, accidental) =
            music::midi_to_degree(ctx.root_midi, ctx.scale, midi, i32::from(transpose));
        let written = music::Pitch::Degree { degree, accidental }
            .shifted_degrees(ctx.harmony.saturating_neg());
        let sounded = written.shifted_degrees(ctx.harmony).transposed(
            i32::from(transpose),
            ctx.root_midi,
            ctx.scale,
        );
        ensure!(
            ctx.midi_of(sounded) == midi,
            "MIDI note {midi} is outside the available degree range for this voice"
        );
        Ok(written)
    }

    fn voice_transpose(
        &self,
        ctx: &EvalContext<'_>,
        lane: &Lane,
        placement_id: Option<Id>,
        placement_voice: &VoiceSlots,
    ) -> i16 {
        let lane_transpose = self
            .resolve_param_native_at(
                ParamRef::Lane {
                    lane: lane.id,
                    slot: VoiceSlotParam::Transpose,
                },
                ctx.song_step,
                ctx.live_values,
            )
            .map_or(0, |v| v.round() as i16);
        let pl_transpose = placement_id
            .and_then(|pid| {
                self.resolve_param_native_at(
                    ParamRef::Placement {
                        placement: pid,
                        slot: VoiceSlotParam::Transpose,
                    },
                    ctx.song_step,
                    ctx.live_values,
                )
                .map(|v| v.round() as i16)
            })
            .unwrap_or_else(|| placement_voice.transpose.unwrap_or(0));
        lane_transpose.saturating_add(pl_transpose)
    }

    /// Apply Voice `transpose` (`lane + placement`) and `dynamics` (`lane * placement`)
    /// to an evaluated event after the chain.
    pub(super) fn apply_voice_for_placement(
        &self,
        ctx: &EvalContext<'_>,
        lane: &Lane,
        placement_id: Option<Id>,
        placement_voice: &VoiceSlots,
        event: &mut NoteEvent,
    ) {
        let transpose = self.voice_transpose(ctx, lane, placement_id, placement_voice);
        self.transpose_event(ctx, event, transpose);
        let lane_dynamics = self
            .resolve_param_native_at(
                ParamRef::Lane {
                    lane: lane.id,
                    slot: VoiceSlotParam::Dynamics,
                },
                ctx.song_step,
                ctx.live_values,
            )
            .unwrap_or(1.0);
        let pl_dynamics = placement_id
            .and_then(|pid| {
                self.resolve_param_native_at(
                    ParamRef::Placement {
                        placement: pid,
                        slot: VoiceSlotParam::Dynamics,
                    },
                    ctx.song_step,
                    ctx.live_values,
                )
            })
            .unwrap_or_else(|| placement_voice.dynamics.unwrap_or(1.0));
        let total_dynamics = lane_dynamics * pl_dynamics;
        if (total_dynamics - 1.0).abs() > 1e-6 {
            event.velocity = event.velocity.scaled(total_dynamics);
            for tone in event.chord_tones_mut() {
                tone.velocity = tone.velocity.scaled(total_dynamics);
            }
        }
    }
}

#[inline]
pub(super) fn lookup_live_value(live_values: &[(ParamRef, f32)], address: ParamRef) -> Option<f32> {
    live_values
        .iter()
        .rev()
        .find(|(target, value)| *target == address && value.is_finite())
        .map(|(_, value)| value.clamp(0.0, 1.0))
}

pub(super) fn shift_degrees(event: &mut NoteEvent, offset: i16) {
    if offset == 0 {
        return;
    }
    event.pitch = event.pitch.shifted_degrees(offset);
    for tone in event.chord_tones_mut() {
        tone.pitch = tone.pitch.shifted_degrees(offset);
    }
}

pub(crate) fn every_target_for_period(
    interval: u16,
    base: Id,
    alt: Id,
    period: i64,
    step_time: i64,
) -> Id {
    let cycle = step_time.div_euclid(period.max(1));
    let iv = i64::from(interval.max(1));
    if cycle.rem_euclid(iv) == iv - 1 {
        alt
    } else {
        base
    }
}

#[inline]
pub(crate) fn reverse_step_i64(time: i64, period: u64) -> i64 {
    let p = (period.max(1)) as i64;
    let cycle = time.div_euclid(p);
    let idx = time.rem_euclid(p);
    cycle * p + (p - 1 - idx)
}

#[inline]
pub(crate) fn reverse_step_pair_i64(time: i64, period: u64) -> (i64, i64) {
    let p = (period.max(1)) as i64;
    let cycle = time.div_euclid(p);
    let idx = time.rem_euclid(p);
    let rev_zero = cycle * p + (p - 1 - idx);
    let rev_frac = cycle * p + (p - 2 - idx).rem_euclid(p);
    (rev_zero, rev_frac)
}

#[inline]
pub(crate) fn reverse_time_f64(time: f64, period: u64, ramp: bool) -> f64 {
    let p = (period.max(1)) as f64;
    let cycle = (time / p).floor();
    let idx = time.rem_euclid(p);
    let rev_in_period = if ramp {
        (p - 1.0 - idx).rem_euclid(p)
    } else {
        let step = idx.floor();
        let frac = idx - step;
        (p - 1.0 - step).rem_euclid(p) + frac
    };
    cycle * p + rev_in_period
}

#[inline]
pub(crate) fn timescale_step_i64(time: i64, num: u16, den: u16) -> i64 {
    (i128::from(time) * i128::from(num.max(1))).div_euclid(i128::from(den.max(1))) as i64
}

#[inline]
pub(crate) fn timescale_time_f64(time: f64, num: u16, den: u16) -> f64 {
    (time * f64::from(num.max(1))) / f64::from(den.max(1))
}

#[inline]
pub(super) fn in_timescale_window(source: f64, start: f64, end: f64) -> bool {
    source >= start - 1e-6 && source < end - 1e-6
}

#[inline]
pub(crate) fn timescale_window(time: i64, num: u16, den: u16) -> (f64, f64, f64, i64, i64) {
    let n = f64::from(num.max(1));
    let d = f64::from(den.max(1));
    let rate = n / d;
    let src_start = (time as f64 * n) / d;
    let src_end = ((time + 1) as f64 * n) / d;
    let first_step = (src_start - 1e-6).floor() as i64;
    let last_step = (src_end - 1e-6).floor() as i64;
    (rate, src_start, src_end, first_step, last_step)
}
