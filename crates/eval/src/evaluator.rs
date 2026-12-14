//! The evaluator: a project's material read over time.
use anyhow::Context;
use cadence_model::material::ConductorAnchor;
use cadence_model::params::ConductorSlotParam;
use cadence_model::material::ContextMode;
use std::collections::HashMap;
use std::collections::HashSet;
use cadence_model::material::Id;
use cadence_model::material::Inheritance;
use cadence_model::material::InstanceAt;
use cadence_model::material::Lane;
use cadence_sound::mixer::LiveFlags;
use cadence_model::material::MAX_DEPTH;
use cadence_dsp::math::MAX_TEMPO_BPM;
use cadence_dsp::math::MIN_TEMPO_BPM;
use cadence_model::material::Node;
use cadence_model::material::NodeBody;
use cadence_model::material::NodeOverrideScope;
use cadence_model::params::NodeParam;
use cadence_model::material::NodeType;
use cadence_model::material::NodeValue;
use cadence_music::event::NoteEvent;
use cadence_sound::mixer::OutParam;
use cadence_model::params::ParamRef;
use cadence_model::material::Placement;
use cadence_model::material::PlacementSample;
use cadence_model::material::PreviewStep;
use cadence_model::material::Project;
use anyhow::Result;
use cadence_model::material::SWING_AMOUNT;
use cadence_model::material::TransformOp;
use cadence_sound::mixer::ValueMode;
use cadence_model::material::ValuePoint;
use cadence_model::material::ValueUnit;
use cadence_model::params::VoiceSlotParam;
use cadence_model::material::VoiceSlots;
use anyhow::bail;
use anyhow::ensure;
use cadence_model::material::eval_value_points;
use cadence_dsp::math::sanitize_bpm;
use cadence_model::material::MAX_LITERAL_STEPS;

/// Reads a project's material over time: contexts, driven parameters, node values and events.
#[derive(Clone, Copy, Debug)]
pub struct Evaluator<'a> {
    pub(crate) project: &'a Project,
}

impl<'a> Evaluator<'a> {
    pub const fn new(project: &'a Project) -> Self {
        Self { project }
    }

    /// The project being read.
    pub const fn project(&self) -> &'a Project {
        self.project
    }
}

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
    pub fn midi_of(&self, pitch: cadence_music::event::Pitch) -> u8 {
        pitch.midi(self.root_midi, self.scale)
    }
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
    pub(super) notes: HashMap<EvalMemoKey, Vec<crate::evaluate::EvaluatedEvent>>,
    pub(super) rhythm_offsets: HashMap<EvalMemoKey, Vec<f32>>,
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

impl Evaluator<'_> {
    /// Effective tempo in BPM at `song_step` (never anchored; always resolves by time).
    /// Inside a covering section, resolves section-level overrides (`live value -> direct
    /// modulation -> section value -> macro`) before `Instance.conductor.tempo` ->
    /// `Section.conductor.tempo`. Only when the section inherits (no section override or
    /// written tempo) does it fall back to `ParamRef::Song { Tempo }` overrides and `self.project.bpm`,
    /// clamped to `[MIN_TEMPO_BPM, MAX_TEMPO_BPM]`.
    pub fn tempo_at(&self, song_step: u64, live_values: &[(ParamRef, f32)]) -> f64 {
        if let Some((inst, sec)) = self.project.instance_at(song_step) {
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
            .unwrap_or(self.project.bpm.as_f64());
        sanitize_bpm(bpm)
    }

    /// Effective swing feel (`0.0..=0.45`) for an event at `song_step`.
    /// Returns `0.0` when `!inherits.feel`; otherwise checks `placement_voice.feel` ->
    /// `lane.voice.feel` (with `ParamRef::Lane { Feel }` dynamic overrides) -> conductor
    /// feel (Section dynamic overrides -> `Instance.conductor.feel` -> `Section.conductor.feel`;
    /// only if inheriting, falls back to Song dynamic overrides -> `self.project.feel`).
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
        if let Some((inst, sec, _)) = self.project.resolve_conductor(anchor) {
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
            DynamicValue::Normalized(norm) => self.project.denormalize_param(address, norm),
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
            address.is_out_gain() && !self.project.modulations.is_empty() && self.project.driver(address).is_some();
        if direct_gain_scale {
            let fader_dynamic = at
                .step()
                .filter(|_| !self.project.instances.is_empty())
                .and_then(|step| self.project.section_value_at(address, step))
                .map(|native| {
                    DynamicValue::Native(native.clamp(0.0, cadence_dsp::gain::MAX_CHANNEL_GAIN))
                })
                .or_else(|| {
                    (!self.project.macros.is_empty() && depth < MAX_DEPTH)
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
                            .project.read_param_native(address)?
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
        if !self.project.modulations.is_empty() {
            if let Some((time, step)) = at.modulation_time() {
                if let Some(norm) =
                    self.modulation_at_depth(address, time, step, live_values, depth)
                {
                    return Some(DynamicValue::Normalized(norm));
                }
            }
        }
        if !self.project.instances.is_empty() {
            if let Some(step) = at.step() {
                if let Some(native) = self.project.section_value_at(address, step) {
                    return Some(DynamicValue::Native(native));
                }
            }
        }
        if !self.project.macros.is_empty() && depth < MAX_DEPTH {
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
                let next = (step.saturating_add(1)) % self.project.arrangement_steps().max(1) as u64;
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
        self.context_for(song_step, self.project.conductor_at(song_step), inherits, &[])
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
        let anchor = self.project.conductor_owner(song_step, placement.context, owner);
        self.context_for_placement(
            song_step,
            placement.context,
            owner,
            anchor,
            self.project.inheritance_in(placement.node, self.project.override_scope_for(anchor)),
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
        let override_scope = self.project.override_scope_for(anchor);
        let (root_midi, scale) = self.project.key_for(song_step, anchor);
        let harmony = match self.project.harmony_for(song_step, anchor) {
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
                let anchor = self.project.conductor_owner(prev_step, ctx.context_mode, ctx.sheet_owner);
                let scope = self.project.override_scope_for(anchor);
                self.context_for_placement(
                    prev_step,
                    ctx.context_mode,
                    ctx.sheet_owner,
                    anchor,
                    self.project.inheritance_in(child, scope),
                    ctx.live_values,
                )
            }),
            None => (time > 0).then_some(*ctx),
        }
    }

    /// A node evaluated on its own: the song's key, no inherited harmony, no song clock.
    pub fn definition_context(&self) -> EvalContext<'_> {
        EvalContext {
            root_midi: self.project.root_midi,
            scale: &self.project.scale,
            harmony: 0,
            song_step: None,
            context_mode: ContextMode::Follow,
            sheet_owner: None,
            override_scope: None,
            live_values: &[],
        }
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
        let m = self.project.driver(address)?;
        let scope = self.project.override_scope_at(song_step);
        self.value_inner_depth(m.node, time, Some(song_step), scope, live_values, depth + 1)
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 1.0))
    }

    fn macro_fanout_at(
        &self,
        address: ParamRef,
        at: ParamTime,
        live_values: &[(ParamRef, f32)],
        depth: usize,
    ) -> Option<f32> {
        let (mac, binding) = self.project.controlling_macro(address)?;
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
                .project.normalize_param_native_with_frames(address, native, frames)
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
                .project.voice_rack(rack_id)?
                .voice_patch()?
                .read_param_normalized(param, frames);
        }
        if let ParamRef::Effect { device, param } = address {
            return self.project.device(device)?.1.read_normalized(param);
        }
        let native = self.project.read_param_native(address)?;
        self.project.normalize_param_native_with_frames(address, native, frames)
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
            .or_else(|| self.project.read_param_native(address))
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
        let sig = self.project.signature_in(id, scope, 0, &mut HashSet::new(), &mut sig_memo)?;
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
        self.project.node_type(id)?;
        self.evaluate_inner(&self.definition_context(), id, time, 0)
    }

    /// Evaluate any node at integer `time` under an explicit [`EvalContext`] (honoring key,
    /// harmony, song step, scoped `node_overrides`, and live parameter values).
    pub fn evaluate_node_in(&self, ctx: &EvalContext<'_>, id: Id, time: i64) -> Result<NodeValue> {
        self.project.node_type_in(id, ctx.override_scope)?;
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
        let (id, _) = self.project.resolve_node_override(ctx.override_scope, id);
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
            .project.node(id)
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
            } => NodeValue::Rhythm(cadence_music::event::euclidean_hit(*pulses, *steps, *rotation, time)),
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
                            let keep = crate::evaluate::det_hash(*seed, id, time, 0) < prob;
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
            matches!(self.project.node_type(id)?, NodeType::Values(_)),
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
        let scope = song_step.and_then(|s| self.project.override_scope_at(s));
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
        let (id, _) = self.project.resolve_node_override(scope, id);
        let node = self.project.node(id).context("Value source is missing")?;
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
                let v = crate::evaluate::splitmix64(
                    seed.wrapping_add(index.wrapping_mul(crate::evaluate::GOLDEN_RATIO_64)),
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
                        let period = self.project.node_period_in(*main, scope)?;
                        let is_ramp = self.project.value_mode_in(*main, scope)? == ValueMode::Ramp;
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
        self.project.node_type(id)?;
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
            self.project.node_type(id)? == NodeType::Notes,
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
        let block = self.project.block(id, None).context("Placement does not exist")?;
        let lane = self.project.lane(block.lane).context("Lane is missing")?;
        let place = block.as_play().context("Block is explicit silence")?;
        ensure!(
            self.project.node_type(place.node)? == NodeType::Notes,
            "Placement node is not Notes"
        );
        let sheets = self.project.sheets();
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
            .project.block(block_id, view_instance)
            .context("Block does not exist")?;
        let Some(place) = block.as_play() else {
            return Ok(Vec::new());
        };
        let lane = self.project.lane(block.lane).context("Lane is missing")?;
        ensure!(
            self.project.node_type(place.node)? == NodeType::Notes,
            "Placement node is not Notes"
        );
        let sheets = self.project.sheets();
        let song_steps = self.project.arrangement_steps() as i64;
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
        sheets: &cadence_model::material::Sheets<'_>,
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
        let period = self.project.node_period_in(base, scope)? as i64;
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
            let p = self.project.node_period_in(id, scope)? as f64;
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
            let p = self.project.node_period_in(child, scope)? as i64;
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

    /// Extract a literal `Rhythm` node from a `Notes` node (source or derived).
    pub fn extract_rhythm(&self, source: Id, id: Id, name: Option<String>) -> Result<Node> {
        let node = self.project.node(source).context("Node missing")?;
        ensure!(
            self.project.node_type(source)? == NodeType::Notes,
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
                let len = self.project.editor_period(source)?;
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
        let node = self.project.node(source).context("Node missing")?;
        ensure!(
            self.project.node_type(source)? == NodeType::Notes,
            "Extract contour requires a Notes node"
        );
        let pitch_offset = |pitch: cadence_music::event::Pitch| -> f32 {
            let degree = match pitch {
                cadence_music::event::Pitch::Degree { degree, .. } => degree,
                cadence_music::event::Pitch::Midi(midi) => self.midi_to_degree(midi).0,
            };
            f32::from(
                (degree - 1).clamp(*cadence_model::material::DEGREE_OFFSET.start(), *cadence_model::material::DEGREE_OFFSET.end()),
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
                let len = self.project.editor_period(source)?;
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
        cadence_music::pitch::pitch_midi(self.project.root_midi, &self.project.scale, degree, accidental, semitones)
    }

    pub fn midi_to_degree(&self, midi: u8) -> (i16, i8) {
        cadence_music::pitch::midi_to_degree(self.project.root_midi, &self.project.scale, midi, 0)
    }

    /// The MIDI note `pitch` sounds in the project key.
    pub fn midi_of(&self, pitch: cadence_music::event::Pitch) -> u8 {
        pitch.midi(self.project.root_midi, self.project.scale.as_slice())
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
            |pitch: cadence_music::event::Pitch| pitch.transposed(i32::from(semitones), ctx.root_midi, ctx.scale);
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
    ) -> Result<cadence_music::event::Pitch> {
        let transpose = reader.map_or(0, |(lane, place)| {
            self.voice_transpose(ctx, lane, Some(place.id), &place.voice)
        });
        // The source degree can lie outside MIDI range before the voice transposes it.
        let (degree, accidental) =
            cadence_music::pitch::midi_to_degree(ctx.root_midi, ctx.scale, midi, i32::from(transpose));
        let written = cadence_music::event::Pitch::Degree { degree, accidental }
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
pub(crate) fn lookup_live_value(live_values: &[(ParamRef, f32)], address: ParamRef) -> Option<f32> {
    live_values
        .iter()
        .rev()
        .find(|(target, value)| *target == address && value.is_finite())
        .map(|(_, value)| value.clamp(0.0, 1.0))
}

pub(crate) fn shift_degrees(event: &mut NoteEvent, offset: i16) {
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
pub(crate) fn in_timescale_window(source: f64, start: f64, end: f64) -> bool {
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
