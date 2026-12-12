//! Project-to-`ScoreWindow` compilation, unified Sound/Score parameter & Macro resolution,
//! per-note Control lock resolution, tempo maps, and Filter envelope patterns.

use super::eval::lookup_live_value;
use super::{
    ContextMode, EvalContext, EventOrigin, Id, Inheritance, InstanceAt, Lane, LiveFlags,
    MacroControl, NodeBody, NodeType, NodeValue, Placement, Project, TransformOp, ValueUnit,
    VoiceSlots, MAX_LINKS,
};
use crate::filter_patterns::{CompiledFilterPattern, MAX_FILTER_ENV_STEPS};
use crate::mixer::{
    CompiledMixerTarget, EffectKind, MixerAutomation, MixerBreakpoint, MixerParamTarget,
    MixerState, OutParam, Rack, RackRef, RackSend,
};
use crate::music::{self, EndRule, NoteEvent, StepCondition, TimeSignature};
use crate::params::{
    resolve_control_for_rack, AddressClass, ControlResolveError, InstrumentParam, ParamRef,
    ValueMode,
};
use crate::score::{FrameValue, ModLane, ParamLock, ScoreEvent, ScoreRack, ScoreWindow};
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;
use std::sync::Arc;

/// Structured diagnostic category emitted by [`Project::check_control_warnings`] for non-bypassed
/// `TransformOp::Control` stages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlWarningKind {
    DuplicateTarget { resolved: String },
    ExceedsMaxLinks { limit: usize },
    Unresolved,
    Ambiguous { matches: Vec<String> },
}

/// One structured diagnostic record returned by [`Project::check_control_warnings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlWarning {
    pub lane_id: Id,
    pub lane_name: String,
    pub node_id: Option<Id>,
    pub node_name: Option<String>,
    pub rack_id: Id,
    pub rack_name: String,
    pub target: Option<String>,
    pub kind: ControlWarningKind,
    pub message: String,
}

impl std::fmt::Display for ControlWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl Project {
    /// Compile any authored project `Node` (`Notes`, `Rhythm`, `Euclidean`, normalized `Values`,
    /// or transforms thereof) into a fixed-size real-time trigger grid for a `Filter` envelope.
    pub fn compile_filter_node(&self, node_id: Id) -> Option<CompiledFilterPattern> {
        self.node(node_id)?;
        let ntype = self.node_type(node_id).ok()?;
        let period = self
            .node_period(node_id)
            .ok()
            .unwrap_or(16)
            .clamp(1, MAX_FILTER_ENV_STEPS as u64) as usize;
        let mut steps = [0u8; MAX_FILTER_ENV_STEPS];
        match ntype {
            NodeType::Notes => {
                let mut per_step: Vec<Vec<(f32, f32)>> = Vec::with_capacity(period);
                let mut has_substep = false;
                let mut eval_buf = Vec::with_capacity(4);
                for t in 0..period {
                    eval_buf.clear();
                    if crate::evaluate::evaluate_notes_into(self, node_id, t as i64, &mut eval_buf)
                        .is_ok()
                    {
                        let mut hits = Vec::new();
                        for ev in &eval_buf {
                            if ev.offset >= 0.125 {
                                has_substep = true;
                            }
                            hits.push((ev.offset, ev.event.velocity.as_f32()));
                        }
                        per_step.push(hits);
                    } else {
                        per_step.push(Vec::new());
                    }
                }
                if has_substep && period <= MAX_FILTER_ENV_STEPS / 2 {
                    let len = (period * 2).min(MAX_FILTER_ENV_STEPS);
                    for (t, hits) in per_step.into_iter().enumerate() {
                        for (offset, vel) in hits {
                            if vel > 0.0 {
                                let sub = usize::from(offset >= 0.125);
                                let idx = (t * 2 + sub).min(len - 1);
                                let v =
                                    (vel.clamp(0.0, 1.0) * 127.0).round().clamp(1.0, 127.0) as u8;
                                steps[idx] = steps[idx].max(v);
                            }
                        }
                    }
                    Some(CompiledFilterPattern {
                        resolution: 32,
                        length: len.max(1) as u8,
                        smooth_attack: false,
                        steps,
                    })
                } else {
                    for (t, hits) in per_step.into_iter().enumerate() {
                        let max_vel = hits.into_iter().map(|(_, v)| v).fold(0.0_f32, f32::max);
                        if max_vel > 0.0 {
                            steps[t] =
                                (max_vel.clamp(0.0, 1.0) * 127.0).round().clamp(1.0, 127.0) as u8;
                        }
                    }
                    Some(CompiledFilterPattern {
                        resolution: 16,
                        length: period.max(1) as u8,
                        smooth_attack: false,
                        steps,
                    })
                }
            }
            NodeType::Rhythm => {
                for (t, slot) in steps[..period].iter_mut().enumerate() {
                    if matches!(
                        self.evaluate_node(node_id, t as i64),
                        Ok(NodeValue::Rhythm(true))
                    ) {
                        *slot = 127;
                    }
                }
                Some(CompiledFilterPattern {
                    resolution: 16,
                    length: period.max(1) as u8,
                    smooth_attack: false,
                    steps,
                })
            }
            NodeType::Values(ValueUnit::Degrees) => None,
            NodeType::Values(ValueUnit::Normalized) => {
                let smooth_attack = self.value_mode(node_id).ok() == Some(ValueMode::Ramp);
                // Preserve exact 1/8 (`TimeScale 1/2`) and 1/32 (`TimeScale 2/1`) resolutions
                // on normalized `Values` so forked multi-resolution filter grooves round-trip identically.
                let (eval_id, resolution, eval_len) = match &self.node(node_id)?.body {
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num, den },
                        bypassed: false,
                        main,
                        ..
                    } if u32::from(*num) == u32::from(*den) * 2 => {
                        let src_len = self
                            .node_period(*main)
                            .ok()
                            .unwrap_or(16)
                            .clamp(1, MAX_FILTER_ENV_STEPS as u64)
                            as usize;
                        (*main, 32u8, src_len)
                    }
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num, den },
                        bypassed: false,
                        main,
                        ..
                    } if u32::from(*den) == u32::from(*num) * 2 => {
                        let src_len = self
                            .node_period(*main)
                            .ok()
                            .unwrap_or(16)
                            .clamp(1, MAX_FILTER_ENV_STEPS as u64)
                            as usize;
                        (*main, 8u8, src_len)
                    }
                    _ => (node_id, 16u8, period),
                };
                for (t, slot) in steps[..eval_len].iter_mut().enumerate() {
                    if let Ok(v) = self.value_inner(eval_id, t as f64) {
                        let c = v.clamp(0.0, 1.0);
                        if c > 0.005 {
                            *slot = (c * 127.0).round().clamp(1.0, 127.0) as u8;
                        }
                    }
                }
                Some(CompiledFilterPattern {
                    resolution,
                    length: eval_len.max(1) as u8,
                    smooth_attack,
                    steps,
                })
            }
        }
    }

    pub(super) fn performance_mixer_with_grooves(
        &self,
        flags: &LiveFlags,
        filter_grooves: Arc<[CompiledFilterPattern]>,
    ) -> MixerState {
        let mut pruned = flags.clone();
        self.prune_flags(&mut pruned);
        let mut filter_env_triggers = Vec::new();
        for dev in self.all_effects() {
            if let EffectKind::Filter(patch) = dev.kind {
                if let Some(node_id) = patch.env_node_id {
                    if let Some(compiled) = self.compile_filter_node(node_id) {
                        filter_env_triggers.push((dev.id, compiled));
                    }
                }
            }
        }
        MixerState {
            automations: Vec::new(),
            ducks: self.ducks.clone(),
            flags: pruned,
            filter_env_triggers,
            filter_grooves,
        }
    }

    fn active_override_scopes(&self) -> Vec<Option<super::NodeOverrideScope>> {
        let mut scopes: Vec<Option<super::NodeOverrideScope>> = vec![None];
        for sec in &self.sections {
            if !sec.node_overrides.is_empty() {
                scopes.push(Some(super::NodeOverrideScope::Section(sec.id)));
            }
        }
        for inst in &self.instances {
            if !inst.node_overrides.is_empty() {
                scopes.push(Some(super::NodeOverrideScope::Instance(inst.id)));
            }
        }
        scopes
    }

    fn lane_root_nodes(&self, lane: &Lane) -> Vec<Id> {
        let mut roots: Vec<Id> = lane
            .placements
            .iter()
            .map(|p| p.node)
            .chain(lane.launch.iter().map(|l| l.node))
            .chain(
                self.sheet_items()
                    .filter(|item| item.lane() == lane.id)
                    .filter_map(|item| item.as_play().map(|p| p.node)),
            )
            .collect();
        roots.sort_unstable();
        roots.dedup();
        roots
    }

    /// True if any reachable non-bypassed `TransformOp::Control` transform on a lane targeting
    /// `address`'s Voice Rack resolves to `address` (across base definitions and active scoped
    /// `node_overrides`).
    pub fn param_has_note_control(&self, address: ParamRef) -> bool {
        let Some((rack_id, voice_param)) = address.as_voice() else {
            return false;
        };
        let Some(patch) = self.voice_rack(rack_id).and_then(Rack::voice_patch) else {
            return false;
        };
        let scopes = self.active_override_scopes();
        for lane in &self.lanes {
            if lane.rack != rack_id {
                continue;
            }
            let roots = self.lane_root_nodes(lane);
            for &scope in &scopes {
                let mut seen = HashSet::new();
                let mut pending = roots.clone();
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
                                pending.push(*main);
                                continue;
                            }
                            if let TransformOp::Control { target } = op {
                                if resolve_control_for_rack(target, patch).ok() == Some(voice_param)
                                {
                                    return true;
                                }
                            }
                            pending.push(*main);
                            if matches!(
                                op,
                                TransformOp::Every { .. }
                                    | TransformOp::Concat
                                    | TransformOp::Stack
                            ) {
                                pending.extend_from_slice(side);
                            }
                        }
                        NodeBody::Variation { base, .. } => pending.push(*base),
                        _ => {}
                    }
                }
            }
        }
        false
    }

    /// Check all reachable non-bypassed `TransformOp::Control` transforms against their lane
    /// Voice Racks, reporting structured unresolved, ambiguous, duplicate-target, or over-limit
    /// diagnostics.
    pub fn check_control_warnings(&self) -> Vec<ControlWarning> {
        let mut warnings = Vec::new();
        let scopes = self.active_override_scopes();
        for lane in &self.lanes {
            let Some(rack) = self.voice_rack(lane.rack) else {
                continue;
            };
            let Some(voice) = rack.voice_patch() else {
                continue;
            };
            let roots = self.lane_root_nodes(lane);

            for &scope in &scopes {
                for &root in &roots {
                    let mut seen_nodes = HashSet::new();
                    let mut pending = vec![root];
                    let mut resolved_targets: Vec<InstrumentParam> = Vec::new();
                    while let Some(raw_id) = pending.pop() {
                        let (node_id, _) = self.resolve_node_override(scope, raw_id);
                        if !seen_nodes.insert(node_id) {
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
                                    pending.push(*main);
                                    continue;
                                }
                                if let TransformOp::Control { target } = op {
                                    match resolve_control_for_rack(target, voice) {
                                        Ok(param) => {
                                            if resolved_targets.contains(&param) {
                                                let resolved = param.short_label();
                                                let message = format!(
                                                "Lane '{}' node '{}' control '{}' resolves to the same target ({resolved}) as another control in the chain",
                                                lane.name,
                                                node.display_name(),
                                                target,
                                            );
                                                push_unique_warning(
                                                    &mut warnings,
                                                    ControlWarning {
                                                        lane_id: lane.id,
                                                        lane_name: lane.name.clone(),
                                                        node_id: Some(node.id),
                                                        node_name: Some(node.display_name()),
                                                        rack_id: rack.id,
                                                        rack_name: rack.name.clone(),
                                                        target: Some(target.clone()),
                                                        kind: ControlWarningKind::DuplicateTarget {
                                                            resolved: resolved.to_string(),
                                                        },
                                                        message,
                                                    },
                                                );
                                            } else {
                                                resolved_targets.push(param);
                                                if resolved_targets.len() > MAX_LINKS {
                                                    let message = format!(
                                                    "Lane '{}' chain exceeds maximum of {MAX_LINKS} per-note controls",
                                                    lane.name
                                                );
                                                    push_unique_warning(
                                                    &mut warnings,
                                                    ControlWarning {
                                                        lane_id: lane.id,
                                                        lane_name: lane.name.clone(),
                                                        node_id: Some(node.id),
                                                        node_name: Some(node.display_name()),
                                                        rack_id: rack.id,
                                                        rack_name: rack.name.clone(),
                                                        target: Some(target.clone()),
                                                        kind: ControlWarningKind::ExceedsMaxLinks {
                                                            limit: MAX_LINKS,
                                                        },
                                                        message,
                                                    },
                                                );
                                                }
                                            }
                                        }
                                        Err(ControlResolveError::NotFound) => {
                                            let message = format!(
                                            "Lane '{}' node '{}' control '{}' does not match any automatable parameter on '{}'",
                                            lane.name,
                                            node.display_name(),
                                            target,
                                            rack.name
                                        );
                                            push_unique_warning(
                                                &mut warnings,
                                                ControlWarning {
                                                    lane_id: lane.id,
                                                    lane_name: lane.name.clone(),
                                                    node_id: Some(node.id),
                                                    node_name: Some(node.display_name()),
                                                    rack_id: rack.id,
                                                    rack_name: rack.name.clone(),
                                                    target: Some(target.clone()),
                                                    kind: ControlWarningKind::Unresolved,
                                                    message,
                                                },
                                            );
                                        }
                                        Err(ControlResolveError::Ambiguous(matches)) => {
                                            let message = format!(
                                            "Lane '{}' node '{}' control '{}' is ambiguous on '{}' (matches: {})",
                                            lane.name,
                                            node.display_name(),
                                            target,
                                            rack.name,
                                            matches.join(", ")
                                        );
                                            push_unique_warning(
                                                &mut warnings,
                                                ControlWarning {
                                                    lane_id: lane.id,
                                                    lane_name: lane.name.clone(),
                                                    node_id: Some(node.id),
                                                    node_name: Some(node.display_name()),
                                                    rack_id: rack.id,
                                                    rack_name: rack.name.clone(),
                                                    target: Some(target.clone()),
                                                    kind: ControlWarningKind::Ambiguous { matches },
                                                    message,
                                                },
                                            );
                                        }
                                    }
                                }
                                pending.push(*main);
                                if matches!(
                                    op,
                                    TransformOp::Every { .. }
                                        | TransformOp::Concat
                                        | TransformOp::Stack
                                ) {
                                    pending.extend_from_slice(side);
                                }
                            }
                            NodeBody::Variation { base, .. } => {
                                pending.push(*base);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        warnings
    }

    pub fn compile(&self) -> Result<ScoreWindow> {
        self.compile_with_flags(&LiveFlags::default())
    }

    pub fn compile_with_flags(&self, flags: &LiveFlags) -> Result<ScoreWindow> {
        self.compile_with_live(flags, &[])
    }

    pub fn compile_with_live(
        &self,
        flags: &LiveFlags,
        live_values: &[(ParamRef, f32)],
    ) -> Result<ScoreWindow> {
        self.compile_with_grooves(
            flags,
            live_values,
            crate::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    /// Compile this project with explicit live parameter values and an explicit compiled
    /// filter groove bank (zero hidden global groove catalog reads).
    pub fn compile_with_grooves(
        &self,
        flags: &LiveFlags,
        live_values: &[(ParamRef, f32)],
        filter_grooves: Arc<[CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        self.validate()?;
        self.compile_validated_with_grooves(flags, live_values, filter_grooves)
    }

    pub(super) fn compile_validated_with_grooves(
        &self,
        flags: &LiveFlags,
        live_values: &[(ParamRef, f32)],
        filter_grooves: Arc<[CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        let length = self.arrangement_steps().max(1);
        let mut out = self.score_builder_with_live_and_grooves(
            self.bars.get(),
            length,
            flags,
            live_values,
            filter_grooves,
        )?;
        for at in 0..out.length {
            out.step_bpm[at] = self.tempo_at(at as u64, live_values);
        }
        let mut sounding = Vec::with_capacity(4);
        let sheets = self.sheets();
        for lane in &self.lanes {
            if !flags.lane_enabled(lane.id) {
                continue;
            }
            for played in sheets.lane(lane.id) {
                let Some(place) = played.as_play() else {
                    continue;
                };
                let owner = played.instance;
                for song_step in played.from..played.until {
                    sounding.clear();
                    self.sounding_events(
                        lane,
                        place.node,
                        place.context,
                        Some(place.id),
                        &place.voice,
                        song_step % 2 == 1,
                        placement_step_source(place, owner, song_step),
                        // The step before carries late events over only when it is heard.
                        (song_step > played.from)
                            .then(|| placement_step_source(place, owner, song_step - 1)),
                        live_values,
                        &mut sounding,
                    )?;
                    for event in sounding.drain(..) {
                        out.write_event(
                            self,
                            EventWrite {
                                at: song_step as usize,
                                offset: event.offset,
                                ctx: event.ctx,
                                rack: lane.rack,
                                event: event.event,
                                controls: event.controls,
                                origin: EventOrigin {
                                    song_step,
                                    lane: lane.id,
                                    placement: place.id,
                                    node: place.node,
                                    rack: lane.rack,
                                    pattern_time: event.pattern_time,
                                    local_exception: event.local_exception,
                                },
                            },
                        )?;
                    }
                }
            }
        }
        let live_addrs: Vec<ParamRef> = live_values.iter().map(|(a, _)| *a).collect();
        out.write_sound_automation(self, &live_addrs, |at| (self, Some(at as u64), live_values))?;
        out.finish()
    }

    /// Build a native `ScoreWindow` builder sized to `(bars, length)` steps, accounting for `live_values`
    /// and an explicit filter groove bank.
    pub(super) fn score_builder_with_live_and_grooves(
        &self,
        bars: usize,
        length: usize,
        flags: &LiveFlags,
        live_values: &[(ParamRef, f32)],
        filter_grooves: Arc<[CompiledFilterPattern]>,
    ) -> Result<ScoreBuilder> {
        let mixer = self.performance_mixer_with_grooves(flags, filter_grooves);
        let mut mod_lanes = VoiceAutomation::default();
        let (racks, master) = build_score_racks(self, &mut mod_lanes, live_values)?;
        Ok(ScoreBuilder {
            title: self.title.to_string(),
            bpm: self.bpm.as_f64(),
            time_signature: self.time_signature,
            root_midi: self.root_midi,
            scale: self.scale.clone(),
            bars,
            end_rule: self.end,
            live_window: None,
            racks,
            master,
            mixer,
            buckets: vec![Vec::new(); length],
            step_bpm: vec![self.bpm.as_f64(); length],
            locks: Vec::new(),
            mod_lanes,
            provenance: Vec::new(),
            required: HashSet::new(),
            length,
        })
    }

    /// Fast sound-only patch update on an existing `ScoreWindow` (skips node evaluation).
    pub fn patch_score_sound(&self, base: &ScoreWindow, flags: &LiveFlags) -> Result<ScoreWindow> {
        self.patch_score_sound_with_grooves(
            base,
            flags,
            crate::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    /// Fast sound-only patch update on an existing `ScoreWindow` with an explicit filter groove bank.
    pub fn patch_score_sound_with_grooves(
        &self,
        base: &ScoreWindow,
        flags: &LiveFlags,
        filter_grooves: Arc<[CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        ensure!(
            base.live_window.is_none(),
            "patch_score_sound only supports arrangement scores"
        );
        let length = base.step_ranges.len().max(1);
        let mut mixer = self.performance_mixer_with_grooves(flags, filter_grooves);
        let mut mod_lanes = VoiceAutomation::default();
        let (mut racks, master) = build_score_racks(self, &mut mod_lanes, &[])?;
        write_sound_automation_into(
            self,
            &mut racks,
            &mut mixer,
            &mut mod_lanes,
            length,
            &[],
            |at| (self, Some(at as u64), &[]),
        )?;
        let mut next = base.with_sound_updates(self.bpm.as_f64(), racks, master, mixer);
        next.mod_lanes = mod_lanes.normalized;
        next.frame_lanes = mod_lanes.frames;
        Ok(next)
    }

    /// The events `node` sounds on `lane` at one step of the song, appended to `out`: its chain
    /// in the resolved conductor context, Voice `transpose` and `dynamics`, and effective `feel`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sounding_events<'a>(
        &'a self,
        lane: &Lane,
        node: Id,
        context: ContextMode,
        placement_id: Option<Id>,
        placement_voice: &VoiceSlots,
        odd: bool,
        now: StepSource<'_>,
        before: Option<StepSource<'_>>,
        live_values: &'a [(ParamRef, f32)],
        out: &mut Vec<Sounding<'a>>,
    ) -> Result<()> {
        let inherits_at = |src: StepSource<'_>| -> Inheritance {
            let scope = src.song_step.and_then(|song_step| {
                let anchor = self.conductor_owner(song_step, context, src.owner);
                self.override_scope_for(anchor)
            });
            self.inheritance_in(node, scope)
        };
        let feel_at = |src: StepSource<'_>, inherits: Inheritance| -> f64 {
            let Some(song_step) = src.song_step else {
                return 0.0;
            };
            let owner = self.conductor_owner(song_step, context, src.owner);
            f64::from(self.feel_for_placement(
                song_step,
                owner,
                lane,
                placement_id,
                placement_voice,
                inherits,
                live_values,
            ))
        };
        if odd {
            let now_inherits = inherits_at(now);
            let feel = feel_at(now, now_inherits);
            if feel <= 0.0 {
                return self.chain_events(
                    lane,
                    node,
                    context,
                    placement_id,
                    placement_voice,
                    now_inherits,
                    now,
                    live_values,
                    out,
                );
            }
            let start = out.len();
            self.chain_events(
                lane,
                node,
                context,
                placement_id,
                placement_voice,
                now_inherits,
                now,
                live_values,
                out,
            )?;
            let mut kept = start;
            for index in start..out.len() {
                let late = f64::from(out[index].offset) + feel;
                if late < 1.0 {
                    let off = (late as f32).clamp(0.0, 0.9999);
                    out[index].offset = off;
                    out[index].event.offset = off;
                    out.swap(kept, index);
                    kept += 1;
                }
            }
            out.truncate(kept);
        } else {
            if let Some(before) = before {
                let prev_inherits = inherits_at(before);
                let prev_feel = feel_at(before, prev_inherits);
                if prev_feel > 0.0 {
                    let start = out.len();
                    self.chain_events(
                        lane,
                        node,
                        context,
                        placement_id,
                        placement_voice,
                        prev_inherits,
                        before,
                        live_values,
                        out,
                    )?;
                    let mut kept = start;
                    for index in start..out.len() {
                        let late = f64::from(out[index].offset) + prev_feel;
                        if late >= 1.0 {
                            let off = ((late - 1.0) as f32).clamp(0.0, 0.9999);
                            out[index].offset = off;
                            out[index].event.offset = off;
                            out.swap(kept, index);
                            kept += 1;
                        }
                    }
                    out.truncate(kept);
                }
            }
            let now_inherits = inherits_at(now);
            self.chain_events(
                lane,
                node,
                context,
                placement_id,
                placement_voice,
                now_inherits,
                now,
                live_values,
                out,
            )?;
        }
        Ok(())
    }

    /// The notes `node` sounds on `lane` at `song_step`, resolved to MIDI: its chain read at
    /// pattern time `time` (and `time_before` on the preceding step when already sounding), in
    /// the resolved conductor and voice context. Matches what the compiler writes for the step.
    #[allow(clippy::too_many_arguments)]
    pub fn node_notes_at(
        &self,
        lane: &Lane,
        node: Id,
        placement_voice: &VoiceSlots,
        context: ContextMode,
        owner: Option<InstanceAt>,
        song_step: u64,
        time: i64,
        time_before: Option<i64>,
        live_values: &[(ParamRef, f32)],
    ) -> Result<Vec<SoundingNote>> {
        let source = |at_step: u64, pt: i64| StepSource {
            time: pt,
            song_step: Some(at_step),
            owner,
            exception: None,
        };
        let mut sounding = Vec::with_capacity(4);
        self.sounding_events(
            lane,
            node,
            context,
            None,
            placement_voice,
            song_step % 2 == 1,
            source(song_step, time),
            song_step
                .checked_sub(1)
                .zip(time_before)
                .map(|(step, pt)| source(step, pt)),
            live_values,
            &mut sounding,
        )?;
        let mut notes = Vec::with_capacity(sounding.len());
        push_sounding_notes(sounding, &mut notes);
        Ok(notes)
    }

    /// The notes `placement` sounds on `lane` at `song_step`, resolved to MIDI: honoring its
    /// pattern phase, placement-local step exceptions, preceding-step swing carry-over (when
    /// `song_step > audible_from`), resolved conductor context, and Voice transpose, dynamics,
    /// and feel. Matches what the compiler writes for the step.
    #[allow(clippy::too_many_arguments)]
    pub fn placement_notes_at(
        &self,
        lane: &Lane,
        placement: &Placement,
        owner: Option<InstanceAt>,
        audible_from: u32,
        song_step: u32,
        live_values: &[(ParamRef, f32)],
        out: &mut Vec<SoundingNote>,
    ) -> Result<()> {
        let mut sounding = Vec::with_capacity(4);
        self.sounding_events(
            lane,
            placement.node,
            placement.context,
            Some(placement.id),
            &placement.voice,
            song_step % 2 == 1,
            placement_step_source(placement, owner, song_step),
            (song_step > audible_from)
                .then(|| placement_step_source(placement, owner, song_step - 1)),
            live_values,
            &mut sounding,
        )?;
        push_sounding_notes(sounding, out);
        Ok(())
    }

    /// One step of a node's chain before feel: either placement-local exception events or
    /// the evaluated chain in the step's resolved context, with Voice transpose and dynamics.
    #[allow(clippy::too_many_arguments)]
    fn chain_events<'a>(
        &'a self,
        lane: &Lane,
        node: Id,
        context: ContextMode,
        placement_id: Option<Id>,
        placement_voice: &VoiceSlots,
        inherits: Inheritance,
        source: StepSource<'_>,
        live_values: &'a [(ParamRef, f32)],
        out: &mut Vec<Sounding<'a>>,
    ) -> Result<()> {
        let ctx = match source.song_step {
            Some(song_step) => {
                let owner = self.conductor_owner(song_step, context, source.owner);
                self.context_for_placement(
                    song_step,
                    context,
                    source.owner,
                    owner,
                    inherits,
                    live_values,
                )
            }
            None => EvalContext {
                context_mode: context,
                sheet_owner: source.owner,
                live_values,
                ..self.definition_context()
            },
        };
        if let Some(exc_events) = source.exception {
            let mut expanded = Vec::with_capacity(exc_events.len());
            self.expand_slot_events(
                &ctx,
                node,
                source.time,
                1,
                exc_events,
                None,
                false,
                &mut expanded,
            );
            for mut ev in expanded {
                self.apply_voice_for_placement(
                    &ctx,
                    lane,
                    placement_id,
                    placement_voice,
                    &mut ev.event,
                );
                out.push(Sounding {
                    offset: ev.offset,
                    event: ev.event,
                    controls: ev.controls,
                    ctx,
                    pattern_time: source.time,
                    local_exception: true,
                });
            }
            return Ok(());
        }
        let mut events = Vec::with_capacity(4);
        crate::evaluate::evaluate_notes_in(self, &ctx, node, source.time, &mut events)?;
        for mut ev in events {
            self.apply_voice_for_placement(
                &ctx,
                lane,
                placement_id,
                placement_voice,
                &mut ev.event,
            );
            out.push(Sounding {
                offset: ev.offset,
                event: ev.event,
                controls: ev.controls,
                ctx,
                pattern_time: source.time,
                local_exception: false,
            });
        }
        Ok(())
    }
}

pub(super) fn placement_step_source<'a>(
    place: &'a Placement,
    owner: Option<InstanceAt>,
    at_step: u32,
) -> StepSource<'a> {
    let local_step = u32::try_from(i64::from(at_step) - i64::from(place.start_step)).ok();
    StepSource {
        time: place.pattern_time(i64::from(at_step)),
        song_step: Some(u64::from(at_step)),
        owner,
        exception: local_step.and_then(|ls| {
            place
                .exceptions
                .iter()
                .find(|o| o.step == ls)
                .map(|o| o.events.as_slice())
        }),
    }
}

pub(super) fn push_sounding_notes(sounding: Vec<Sounding<'_>>, out: &mut Vec<SoundingNote>) {
    out.reserve(sounding.len());
    for event in sounding {
        let local_exception = event.local_exception;
        out.push(SoundingNote {
            offset: event.offset,
            midi: event.ctx.midi_of(event.event.pitch),
            velocity: event.event.velocity.as_f32(),
            gate: event.event.gate.as_f32(),
            local_exception,
        });
        out.extend(event.event.chord.iter().map(|tone| SoundingNote {
            offset: event.offset,
            midi: event.ctx.midi_of(tone.pitch),
            velocity: tone.velocity.as_f32(),
            gate: tone.gate.as_f32(),
            local_exception,
        }));
    }
}

fn push_unique_warning(warnings: &mut Vec<ControlWarning>, warning: ControlWarning) {
    if !warnings.iter().any(|w| w.message == warning.message) {
        warnings.push(warning);
    }
}

/// One note a lane/node sounds on a step, resolved to a MIDI note in its context.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundingNote {
    pub offset: f32,
    pub midi: u8,
    pub velocity: f32,
    pub gate: f32,
    pub local_exception: bool,
}

/// Where a placement or live launch reads from on one step of the song.
#[derive(Clone, Copy)]
pub(super) struct StepSource<'a> {
    /// The pattern time the node's chain is read at.
    pub(super) time: i64,
    /// The song step the events sound at, which decides conductor context and driven
    /// score parameters. `None` away from the arrangement's clock.
    pub(super) song_step: Option<u64>,
    /// Owning section instance for `Own`-context section/instance items (including pickups
    /// and tails), or `None` for Song placements and live overrides.
    pub(super) owner: Option<InstanceAt>,
    /// Placement-local replacement events for this step (`Some(&[])` is explicit rest).
    pub(super) exception: Option<&'a [NoteEvent]>,
}

/// One event sounded on a step, ready to be written into the compiled score.
pub(super) struct Sounding<'a> {
    pub(super) offset: f32,
    pub(super) event: NoteEvent,
    pub(super) controls: Vec<(String, f32)>,
    pub(super) ctx: EvalContext<'a>,
    pub(super) pattern_time: i64,
    pub(super) local_exception: bool,
}

/// Native `ScoreWindow` builder shared by song compilation and live sliding rings.
pub(super) struct ScoreBuilder {
    title: String,
    bpm: f64,
    time_signature: TimeSignature,
    root_midi: u8,
    scale: Vec<i8>,
    bars: usize,
    end_rule: EndRule,
    pub(super) live_window: Option<crate::score::LiveWindow>,
    racks: Vec<ScoreRack>,
    master: Rack,
    mixer: MixerState,
    /// Per-step events with the order of the lane that wrote each one, so events that reach
    /// one Voice Rack at the same instant arrive in lane order.
    buckets: Vec<Vec<(usize, ScoreEvent)>>,
    pub(super) step_bpm: Vec<f64>,
    locks: Vec<ParamLock>,
    mod_lanes: VoiceAutomation,
    provenance: Vec<EventOrigin>,
    required: HashSet<Id>,
    length: usize,
}

pub(super) type SoundSlotCtx<'a> = (&'a Project, Option<u64>, &'a [(ParamRef, f32)]);

pub(super) struct EventWrite<'a> {
    pub(super) at: usize,
    pub(super) offset: f32,
    /// The context the event sounds in; its key turns the event's pitch into a MIDI note.
    pub(super) ctx: EvalContext<'a>,
    pub(super) rack: Id,
    pub(super) event: NoteEvent,
    pub(super) controls: Vec<(String, f32)>,
    pub(super) origin: EventOrigin,
}

impl ScoreBuilder {
    pub(super) fn rack_index(&self, rack: Id) -> Option<usize> {
        self.racks.iter().position(|r| r.rack.id == rack)
    }

    /// Writes one interpreted sub-step event at timeline slot `at` with fractional
    /// `offset ∈ [0.0, 1.0)`. Every lane naming a Voice Rack writes to it in lane order.
    pub(super) fn write_event(&mut self, song: &Project, write: EventWrite<'_>) -> Result<()> {
        let EventWrite {
            at,
            offset,
            ctx,
            rack,
            mut event,
            controls,
            origin,
        } = write;
        let index = self
            .rack_index(rack)
            .context("Lane voice rack is missing from the score")?;
        let rack_idx = index as u8;
        let lane_order = song
            .lanes
            .iter()
            .position(|lane| lane.id == origin.lane)
            .unwrap_or(usize::MAX);
        let clamped_offset = offset.clamp(0.0, 0.9999);
        event.offset = clamped_offset;
        event.condition = StepCondition::ALWAYS;
        event.probability = 1.0;
        event.retrigger = 1;
        music::validate_note_event(&event).with_context(|| {
            format!("Resolved node {} at step {}", origin.node, origin.song_step)
        })?;

        // Resolve against the receiving patch. Only distinct targets count against the
        // per-hit budget. A downstream stage always wins when it addresses the same control.
        let first_lock = self.locks.len();
        if !controls.is_empty() {
            let voice = self.racks[index]
                .voice()
                .context("Control target must be a voice rack")?;
            for (name, value) in controls {
                let Ok(target) = resolve_control_for_rack(&name, voice) else {
                    // Unresolved and ambiguous names are reported by check_control_warnings.
                    continue;
                };
                let resolved = &mut self.locks[first_lock..];
                if let Some(existing) = resolved.iter_mut().find(|lock| lock.target == target) {
                    existing.value = value;
                } else {
                    ensure!(
                        resolved.len() < MAX_LINKS,
                        "Lane {} node {} at step {} exceeds maximum of {MAX_LINKS} per-note controls at '{name}'",
                        origin.lane, origin.node, origin.song_step
                    );
                    self.locks.push(ParamLock { target, value });
                }
            }
        }
        let lock_start =
            u32::try_from(first_lock).context("Score lock table exceeds address range")?;
        let lock_len = u16::try_from(self.locks.len() - first_lock)
            .context("Score event lock count exceeds address range")?;

        let midi = ctx.midi_of(event.pitch);
        let mut chord = [crate::score::ResolvedChordTone::default(); crate::music::MAX_CHORD_TONES];
        let chord_len = event.chord.len().min(crate::music::MAX_CHORD_TONES);
        for (i, tone) in event.chord.iter().take(chord_len).enumerate() {
            chord[i] = crate::score::ResolvedChordTone {
                midi: ctx.midi_of(tone.pitch),
                velocity: tone.velocity.as_f32(),
                gate: tone.gate.as_f32(),
            };
        }
        let score_event = ScoreEvent {
            rack_idx,
            lane_id: (origin.lane != 0).then_some(origin.lane),
            offset: clamped_offset,
            midi,
            velocity: event.velocity.as_f32(),
            gate: event.gate.as_f32(),
            chord,
            chord_len: chord_len as u8,
            lock_start,
            lock_len,
        };
        self.buckets[at].push((lane_order, score_event));
        self.required.insert(rack);
        self.provenance.push(origin);
        Ok(())
    }

    /// Compile every time-varying Sound `ParamRef` (modulations, section/instance values,
    /// dynamic macro fan-outs, and live values) across all slots `0..self.length` using the
    /// unified precedence: `live value -> direct modulation -> section value -> macro -> constant`.
    /// Direct modulations targeting Out gain compile to multiplicative `OutGainScale`.
    pub(super) fn write_sound_automation<'a>(
        &mut self,
        statics: &'a Project,
        live_addresses: &[ParamRef],
        slot_ctx: impl FnMut(usize) -> SoundSlotCtx<'a>,
    ) -> Result<()> {
        write_sound_automation_into(
            statics,
            &mut self.racks,
            &mut self.mixer,
            &mut self.mod_lanes,
            self.length,
            live_addresses,
            slot_ctx,
        )
    }

    pub(super) fn finish(mut self) -> Result<ScoreWindow> {
        let mut events = Vec::new();
        let mut step_ranges = Vec::with_capacity(self.length);
        for mut bucket in self.buckets {
            bucket.sort_by(|(lane_a, a), (lane_b, b)| {
                a.offset
                    .total_cmp(&b.offset)
                    .then_with(|| a.rack_idx.cmp(&b.rack_idx))
                    .then_with(|| lane_a.cmp(lane_b))
            });
            let start = events.len() as u32;
            events.extend(bucket.into_iter().map(|(_, event)| event));
            let end = events.len() as u32;
            step_ranges.push((start, end));
        }
        // Leave `step_bpm` empty when every slot equals `self.bpm` so sound-only tempo updates
        // via `ScoreWindow::with_sound_updates` take effect immediately without stale maps.
        if self.step_bpm.iter().all(|&b| (b - self.bpm).abs() < 1e-9) {
            self.step_bpm.clear();
        }
        let mut required_rack_ids: Vec<_> = self.required.into_iter().collect();
        required_rack_ids.sort_unstable();
        self.provenance
            .sort_by_key(|p| (p.song_step, p.rack, p.placement));
        let score = ScoreWindow {
            title: self.title,
            bpm: self.bpm,
            time_signature: self.time_signature,
            root_midi: self.root_midi,
            scale: self.scale,
            bars: self.bars,
            end_rule: self.end_rule,
            live_window: self.live_window,
            racks: self.racks,
            master: self.master,
            mixer: self.mixer,
            events,
            step_ranges,
            step_bpm: self.step_bpm,
            locks: self.locks,
            mod_lanes: self.mod_lanes.normalized,
            frame_lanes: self.mod_lanes.frames,
            required_rack_ids,
            provenance: self.provenance,
        };
        score.validate()?;
        Ok(score)
    }
}

#[derive(Default)]
struct VoiceAutomation {
    normalized: Vec<ModLane>,
    frames: Vec<ModLane<FrameValue>>,
}

impl VoiceAutomation {
    fn set_frame_lane(&mut self, lane: ModLane<FrameValue>) {
        upsert_mod_lane(&mut self.frames, lane);
    }

    fn group_samplers(&mut self) {
        self.frames.sort_unstable_by_key(ModLane::sampler);
    }
}

fn write_sound_automation_into<'a>(
    statics: &'a Project,
    racks: &mut [ScoreRack],
    mixer: &mut MixerState,
    mod_lanes: &mut VoiceAutomation,
    length: usize,
    live_addresses: &[ParamRef],
    mut slot_ctx: impl FnMut(usize) -> SoundSlotCtx<'a>,
) -> Result<()> {
    let slots: Vec<SoundSlotCtx<'a>> = (0..length).map(&mut slot_ctx).collect();

    // Gather unique Project references across `statics` and all slots (typically 1-2),
    // plus every live address appearing in either `live_addresses` or any slot's slice.
    let mut unique_projects: Vec<&'a Project> = vec![statics];
    let mut all_live_addrs: Vec<ParamRef> = live_addresses.to_vec();
    for &(song, _, live) in &slots {
        if !unique_projects.iter().any(|&p| std::ptr::eq(p, song)) {
            unique_projects.push(song);
        }
        for &(addr, _) in live {
            if !all_live_addrs.contains(&addr) {
                all_live_addrs.push(addr);
            }
        }
    }

    // 1. Identify Racks with direct `Out { Gain }` modulations (multiplicative scale).
    let mut direct_gain_racks: Vec<RackRef> = Vec::new();
    for &proj in &unique_projects {
        for m in &proj.modulations {
            if let ParamRef::Out {
                rack,
                param: OutParam::Gain,
            } = m.target
            {
                if !direct_gain_racks.contains(&rack) {
                    direct_gain_racks.push(rack);
                }
            }
        }
    }

    // 2. Identify macros that vary over time or carry live values.
    let mut dynamic_macros: HashSet<u8> = HashSet::new();
    for &addr in &all_live_addrs {
        if let ParamRef::Macro { index } = addr {
            dynamic_macros.insert(index);
        }
    }
    for &proj in &unique_projects {
        for m in &proj.modulations {
            if let ParamRef::Macro { index } = m.target {
                dynamic_macros.insert(index);
            }
        }
        for sec in &proj.sections {
            for &(addr, _) in &sec.values {
                if let ParamRef::Macro { index } = addr {
                    dynamic_macros.insert(index);
                }
            }
        }
        for inst in &proj.instances {
            for &(addr, _) in &inst.values {
                if let ParamRef::Macro { index } = addr {
                    dynamic_macros.insert(index);
                }
            }
        }
    }

    // 3. Collect all non-Macro Sound addresses needing compiled automation lanes.
    let mut sound_targets: Vec<ParamRef> = Vec::new();
    let mut push_sound = |addr: ParamRef| {
        if addr.static_class() == AddressClass::Sound
            && !matches!(addr, ParamRef::Macro { .. })
            && !sound_targets.contains(&addr)
        {
            sound_targets.push(addr);
        }
    };

    for &proj in &unique_projects {
        let mut macros_sorted: Vec<&MacroControl> = proj.macros.iter().collect();
        macros_sorted.sort_by_key(|m| m.index);
        for mac in macros_sorted {
            if dynamic_macros.contains(&mac.index) {
                for binding in &mac.bindings {
                    push_sound(binding.target);
                }
            }
        }
        for sec in &proj.sections {
            for &(addr, _) in &sec.values {
                push_sound(addr);
            }
        }
        for inst in &proj.instances {
            for &(addr, _) in &inst.values {
                push_sound(addr);
            }
        }
        // Direct Sound modulations (except OutGain which compiles to OutGainScale).
        for m in &proj.modulations {
            if !m.target.is_out_gain() {
                push_sound(m.target);
            }
        }
    }
    for &addr in &all_live_addrs {
        if let ParamRef::Out {
            rack,
            param: OutParam::Gain,
        } = addr
        {
            if direct_gain_racks.contains(&rack) {
                // Live value on a directly modulated Out gain rides `OutGainScale`.
                continue;
            }
        }
        push_sound(addr);
    }

    // 4. Emit multiplicative `OutGainScale` automations.
    for rack in &direct_gain_racks {
        let addr = ParamRef::Out {
            rack: *rack,
            param: OutParam::Gain,
        };
        let mode = statics
            .driver(addr)
            .and_then(|m| statics.value_mode(m.node).ok())
            .unwrap_or(ValueMode::Hold);
        let mut points = Vec::with_capacity(length);
        for (at, &(song, song_step_opt, live)) in slots.iter().enumerate() {
            let value = if let Some(v) = lookup_live_value(live, addr) {
                v
            } else if let Some(m) = song.driver(addr).or_else(|| statics.driver(addr)) {
                let step = song_step_opt.unwrap_or(0);
                let source = if song.node(m.node).is_some() {
                    song
                } else {
                    statics
                };
                let raw = source.value_inner_at(m.node, step as f64, song_step_opt, live)?;
                if raw.is_finite() {
                    raw.clamp(0.0, 1.0)
                } else {
                    1.0
                }
            } else {
                1.0
            };
            points.push(MixerBreakpoint {
                step: at as u32,
                value,
            });
        }
        upsert_mixer_automation(
            &mut mixer.automations,
            MixerAutomation {
                target: CompiledMixerTarget::OutGainScale { rack: *rack },
                mode,
                points,
            },
        );
    }

    // 5. Emit `ModLane` and `MixerAutomation` lanes for all other dynamic Sound targets.
    for addr in sound_targets {
        let mode = statics.sound_lane_mode(addr);
        if let Some((rack, target)) = addr.as_voice().filter(|(_, param)| param.is_frame_based()) {
            if let Some(index) = racks.iter().position(|r| r.rack.id == rack) {
                let values = slots
                    .iter()
                    .map(|&(song, step, live)| song.frame_value_at(addr, step, live))
                    .collect();
                mod_lanes.set_frame_lane(ModLane {
                    rack_idx: index as u8,
                    target,
                    mode,
                    values,
                });
            }
            continue;
        }
        let is_direct_gain = matches!(
            addr,
            ParamRef::Out {
                rack,
                param: OutParam::Gain,
            } if direct_gain_racks.contains(&rack)
        );
        let mut values = Vec::with_capacity(length);
        for &(song, song_step_opt, live) in &slots {
            let value = if is_direct_gain {
                // Direct gain modulation + live value ride `OutGainScale`; fader trim
                // still follows section values, macro fan-out, and written fader level.
                resolve_out_fader_only(song, statics, addr, song_step_opt, live)
            } else {
                song.resolve_param_at(addr, song_step_opt, live)
                    .or_else(|| statics.resolve_param_at(addr, song_step_opt, live))
                    .unwrap_or(0.0)
            };
            let clean = if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            };
            values.push(clean);
        }
        if let Some((rack_id, param)) = addr.as_voice() {
            if param.is_automatable() {
                if let Some(rack_idx) = racks.iter().position(|r| r.rack.id == rack_id) {
                    upsert_mod_lane(
                        &mut mod_lanes.normalized,
                        ModLane {
                            rack_idx: rack_idx as u8,
                            target: param,
                            mode,
                            values,
                        },
                    );
                }
            }
            continue;
        }
        let make_points = |vals: &[f32]| -> Vec<MixerBreakpoint> {
            vals.iter()
                .enumerate()
                .map(|(at, &value)| MixerBreakpoint {
                    step: at as u32,
                    value,
                })
                .collect()
        };
        match addr {
            ParamRef::Effect { device, param } => {
                upsert_mixer_automation(
                    &mut mixer.automations,
                    MixerAutomation {
                        target: MixerParamTarget::Device {
                            device_id: device,
                            param,
                        }
                        .into(),
                        mode,
                        points: make_points(&values),
                    },
                );
            }
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => {
                upsert_mixer_automation(
                    &mut mixer.automations,
                    MixerAutomation {
                        target: MixerParamTarget::RackMod {
                            rack,
                            modulator,
                            param,
                        }
                        .into(),
                        mode,
                        points: make_points(&values),
                    },
                );
            }
            ParamRef::RackModLink { rack, link } => {
                upsert_mixer_automation(
                    &mut mixer.automations,
                    MixerAutomation {
                        target: MixerParamTarget::RackModLink { rack, link }.into(),
                        mode,
                        points: make_points(&values),
                    },
                );
            }
            ParamRef::Out { rack, param } => {
                upsert_mixer_automation(
                    &mut mixer.automations,
                    MixerAutomation {
                        target: MixerParamTarget::Out { rack, param }.into(),
                        mode,
                        points: make_points(&values),
                    },
                );
            }
            ParamRef::Send { rack, target } => {
                if matches!(rack, RackRef::Rack(_)) {
                    upsert_rack_send(
                        racks,
                        rack,
                        target,
                        values.first().copied().unwrap_or(0.0),
                        false,
                    );
                    upsert_mixer_automation(
                        &mut mixer.automations,
                        MixerAutomation {
                            target: MixerParamTarget::Send { rack, target }.into(),
                            mode,
                            points: make_points(&values),
                        },
                    );
                }
            }
            ParamRef::Rack { .. }
            | ParamRef::Zone { .. }
            | ParamRef::Module { .. }
            | ParamRef::Cable { .. }
            | ParamRef::Macro { .. }
            | ParamRef::Node { .. }
            | ParamRef::Lane { .. }
            | ParamRef::Placement { .. }
            | ParamRef::Song { .. }
            | ParamRef::Section { .. } => {}
        }
    }
    mod_lanes.group_samplers();
    Ok(())
}

impl Project {
    pub(super) fn sound_lane_mode(&self, target: ParamRef) -> ValueMode {
        self.driver(target)
            .or_else(|| {
                let (mac, _) = self.controlling_macro(target)?;
                self.driver(ParamRef::Macro { index: mac.index })
            })
            .and_then(|m| self.value_mode(m.node).ok())
            .unwrap_or(ValueMode::Hold)
    }
}

fn resolve_out_fader_only(
    song: &Project,
    statics: &Project,
    addr: ParamRef,
    song_step: Option<u64>,
    live_values: &[(ParamRef, f32)],
) -> f32 {
    if let Some(step) = song_step {
        if let Some(native) = song
            .section_value_at(addr, step)
            .or_else(|| statics.section_value_at(addr, step))
        {
            if let Some(norm) = song.normalize_param_native(addr, native) {
                return norm;
            }
        }
    }
    let macro_val = |proj: &Project| -> Option<f32> {
        let (mac, binding) = proj.controlling_macro(addr)?;
        let x =
            proj.resolve_param_at(ParamRef::Macro { index: mac.index }, song_step, live_values)?;
        Some(binding.evaluate(x))
    };
    if let Some(v) = macro_val(song).or_else(|| macro_val(statics)) {
        return v;
    }
    song.read_param_native(addr)
        .and_then(|v| song.normalize_param_native(addr, v))
        .or_else(|| {
            statics
                .read_param_native(addr)
                .and_then(|v| statics.normalize_param_native(addr, v))
        })
        .unwrap_or(0.0)
}

fn build_score_racks(
    project: &Project,
    mod_lanes: &mut VoiceAutomation,
    live_values: &[(ParamRef, f32)],
) -> Result<(Vec<ScoreRack>, Rack)> {
    let mut racks: Vec<ScoreRack> = project.racks.iter().cloned().map(ScoreRack::new).collect();
    let mut master = project.master.clone();
    if !project.macros.is_empty() {
        apply_static_macros(project, live_values, &mut racks, &mut master, mod_lanes);
        mod_lanes.group_samplers();
    }
    for sr in &mut racks {
        // Compile zone DAGs AFTER static macros mutate the voice patch so `CompiledCable.amount`
        // reflects any static macro overrides on patch cables.
        sr.compile_zones()?;
    }
    Ok((racks, master))
}

fn macro_is_dynamic(project: &Project, index: u8, live_values: &[(ParamRef, f32)]) -> bool {
    let addr = ParamRef::Macro { index };
    project.driver(addr).is_some()
        || live_values.iter().any(|(a, _)| *a == addr)
        || project
            .sections
            .iter()
            .any(|s| s.values.iter().any(|(a, _)| *a == addr))
        || project
            .instances
            .iter()
            .any(|i| i.values.iter().any(|(a, _)| *a == addr))
}

fn target_has_automation(
    project: &Project,
    live_values: &[(ParamRef, f32)],
    target: ParamRef,
) -> bool {
    if project.modulations.iter().any(|m| m.target == target)
        || live_values.iter().any(|(a, _)| *a == target)
        || project
            .sections
            .iter()
            .any(|s| s.values.iter().any(|(a, _)| *a == target))
        || project
            .instances
            .iter()
            .any(|i| i.values.iter().any(|(a, _)| *a == target))
    {
        return true;
    }
    project.macros.iter().any(|mac| {
        macro_is_dynamic(project, mac.index, live_values)
            && mac.bindings.iter().any(|b| b.target == target)
    })
}

fn apply_static_macros(
    project: &Project,
    live_values: &[(ParamRef, f32)],
    racks: &mut [ScoreRack],
    master: &mut Rack,
    mod_lanes: &mut VoiceAutomation,
) {
    let mut ordered: Vec<&MacroControl> = project.macros.iter().collect();
    ordered.sort_by_key(|m| m.index);
    for mac in ordered {
        if macro_is_dynamic(project, mac.index, live_values) {
            continue;
        }
        for binding in &mac.bindings {
            if binding.target.static_class() != AddressClass::Sound {
                continue;
            }
            let norm = binding.evaluate(mac.value);
            if let Some((rack_id, param)) = binding.target.as_voice() {
                if param.is_frame_based() {
                    // Frame-based Sampler controls must resolve against the loaded
                    // sample's real `sample.frames` on the audio engine, never `0`.
                    if !target_has_automation(project, live_values, binding.target) {
                        if let Some(rack_idx) = racks.iter().position(|r| r.rack.id == rack_id) {
                            mod_lanes.set_frame_lane(ModLane {
                                rack_idx: rack_idx as u8,
                                target: param,
                                mode: ValueMode::Hold,
                                values: vec![FrameValue::Normalized(norm.clamp(0.0, 1.0))],
                            });
                        }
                    }
                } else if let Some(voice) = racks
                    .iter_mut()
                    .find(|r| r.rack.id == rack_id)
                    .and_then(|r| r.rack.voice_patch_mut())
                {
                    voice.write_param_normalized(param, norm, 0);
                }
                continue;
            }
            match binding.target {
                ParamRef::Out { rack, param } => {
                    let out = match rack {
                        RackRef::Master => Some(&mut master.out),
                        RackRef::Rack(id) => racks
                            .iter_mut()
                            .find(|r| r.rack.id == id)
                            .map(|r| &mut r.rack.out),
                    };
                    if let Some(out) = out {
                        match param {
                            OutParam::Gain => out.gain = param.denormalize(norm),
                            OutParam::Pan => out.pan = param.denormalize(norm),
                        }
                    }
                }
                ParamRef::Send { rack, target } => {
                    upsert_rack_send(racks, rack, target, norm, true);
                }
                ParamRef::Effect { device, param } => {
                    if let Some(dev) = racks
                        .iter_mut()
                        .flat_map(|r| r.rack.chain.iter_mut())
                        .chain(master.chain.iter_mut())
                        .find(|d| d.id == device)
                    {
                        let _ = dev.write_normalized(param, norm);
                    }
                }
                ParamRef::RackMod {
                    rack,
                    modulator,
                    param,
                } => {
                    let target_rack = match rack {
                        RackRef::Master => Some(&mut *master),
                        RackRef::Rack(id) => racks
                            .iter_mut()
                            .find(|r| r.rack.id == id)
                            .map(|r| &mut r.rack),
                    };
                    if let Some(m) = target_rack.and_then(|r| r.modulator_mut(modulator)) {
                        let _ = m.kind.write_normalized(param, norm);
                    }
                }
                ParamRef::RackModLink { rack, link } => {
                    let target_rack = match rack {
                        RackRef::Master => Some(&mut *master),
                        RackRef::Rack(id) => racks
                            .iter_mut()
                            .find(|r| r.rack.id == id)
                            .map(|r| &mut r.rack),
                    };
                    if let Some(l) = target_rack.and_then(|r| r.mod_link_mut(link)) {
                        l.amount = crate::mixer::RackModLink::denormalize_amount(norm);
                    }
                }
                ParamRef::Rack { .. }
                | ParamRef::Zone { .. }
                | ParamRef::Module { .. }
                | ParamRef::Cable { .. }
                | ParamRef::Macro { .. }
                | ParamRef::Node { .. }
                | ParamRef::Lane { .. }
                | ParamRef::Placement { .. }
                | ParamRef::Song { .. }
                | ParamRef::Section { .. } => {}
            }
        }
    }
}

/// Ensure a Rack carries a [`RackSend`] for `target`, optionally overwriting an existing
/// send's static level (used by static Macro overrides, automated Send lanes, and fast patches).
fn upsert_rack_send(
    racks: &mut [ScoreRack],
    rack: RackRef,
    target: u64,
    amount: f32,
    overwrite_existing: bool,
) {
    let RackRef::Rack(id) = rack else {
        return;
    };
    let clamped = amount.clamp(0.0, 1.0);
    if let Some(sr) = racks.iter_mut().find(|r| r.rack.id == id) {
        if let Some(send) = sr.rack.out.sends.iter_mut().find(|s| s.target == target) {
            if overwrite_existing {
                send.amount = clamped;
            }
        } else {
            sr.rack.out.sends.push(RackSend {
                target,
                amount: clamped,
            });
        }
    }
}

fn upsert_mod_lane<T>(lanes: &mut Vec<ModLane<T>>, lane: ModLane<T>) {
    if let Some(existing) = lanes
        .iter_mut()
        .find(|l| l.rack_idx == lane.rack_idx && l.target == lane.target)
    {
        *existing = lane;
    } else {
        lanes.push(lane);
    }
}

fn upsert_mixer_automation(automations: &mut Vec<MixerAutomation>, lane: MixerAutomation) {
    if let Some(existing) = automations.iter_mut().find(|l| l.target == lane.target) {
        *existing = lane;
    } else {
        automations.push(lane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{NoteGate, Velocity};
    use crate::material::{Key, Node, Section, SectionInstance, StepChange};
    use crate::mixer::Rack;
    use crate::music::{ChordTone, Pitch};
    use crate::rack::RackPatch;

    #[test]
    fn sampler_frame_drivers_keep_native_pins_between_normalized_sources() {
        use crate::macros::MacroBinding;
        use crate::material::{Modulation, ValuePoint};
        use crate::rack::ModuleParam;
        let mut project = Project::empty();
        project
            .racks
            .push(Rack::voice(1, "Chop", RackPatch::default_sampler()));
        let address = ParamRef::Module {
            rack: 1,
            zone: 1,
            module: 1,
            param: ModuleParam::SampleStart,
        };
        let mut section = Section::new(1, "Chorus", 4);
        section.values.push((address, 343.0));
        let mut second = SectionInstance::new(2, 1, 8);
        second.values.push((address, 1_301.0));
        project.sections.push(section);
        project
            .instances
            .extend([SectionInstance::new(1, 1, 4), second]);

        let at = |score: &ScoreWindow, pos: f64| {
            score
                .sampler_controls(0, 1, pos)
                .next()
                .unwrap()
                .1
                .sample_start
        };
        let plain = project.compile().unwrap();
        assert_eq!(at(&plain, 3.5), FrameValue::Written);
        assert_eq!(at(&plain, 4.0), FrameValue::Native(343));
        assert_eq!(at(&plain, 8.0), FrameValue::Native(1_301));
        assert_eq!(at(&plain, 12.0), FrameValue::Written);
        assert!(plain.sampler_controls(0, 2, 4.0).next().is_none());

        let mut mac = MacroControl::new(0, "Window");
        mac.value = 0.25;
        mac.bindings.push(MacroBinding::new(address, 0.0, 1.0));
        project.macros.push(mac);
        let flags = LiveFlags::default();
        let patched = project.patch_score_sound(&plain, &flags).unwrap();
        assert_eq!(patched.frame_lanes, project.compile().unwrap().frame_lanes);
        assert_eq!(at(&patched, 3.5), FrameValue::Normalized(0.25));
        assert_eq!(at(&patched, 4.0), FrameValue::Native(343));
        assert_eq!(at(&patched, 12.0), FrameValue::Normalized(0.25));

        project.nodes.push(Node::named(
            1,
            "Ramp",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                mode: ValueMode::Ramp,
                period: 2,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.0,
                    },
                    ValuePoint {
                        step: 1,
                        value: 1.0,
                    },
                ],
            },
        ));
        project.modulations.push(Modulation {
            id: 1,
            name: "Sweep".into(),
            target: ParamRef::Macro { index: 0 },
            node: 1,
        });
        let curve = project.compile().unwrap();
        for (position, expected) in [
            (2.5, FrameValue::Normalized(0.5)),
            (3.5, FrameValue::Normalized(1.0)),
            (11.75, FrameValue::Native(1_301)),
            (12.5, FrameValue::Normalized(0.5)),
        ] {
            assert_eq!(at(&curve, position), expected);
            assert_eq!(
                project
                    .sampler_controls_at(1, 1, 1, position, &[])
                    .sample_start,
                expected
            );
        }
        project.modulations[0].target = address;
        let direct = project.compile().unwrap();
        assert_eq!(at(&direct, 4.5), FrameValue::Normalized(0.5));
        let riding = project
            .compile_with_live(&flags, &[(address, 0.75)])
            .unwrap();
        assert_eq!(at(&riding, 4.5), FrameValue::Normalized(0.75));
    }

    #[test]
    fn placement_notes_at_matches_compiler_with_local_exceptions_retrigger_and_swing_carry() {
        let mut p = Project::empty();
        p.bars = crate::domain::BarCount::new(2).unwrap();
        p.feel = Some(0.35);
        p.racks
            .push(Rack::voice(1, "Lead", RackPatch::default_synth()));
        p.nodes.push(Node::named(
            1,
            "Base",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    NoteEvent::degree(0, 1)
                        .with_velocity(Velocity::new(0.8).unwrap())
                        .with_gate(NoteGate::new(0.5).unwrap()),
                    NoteEvent::degree(1, 3)
                        .with_offset(0.75)
                        .with_velocity(Velocity::new(0.7).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::degree(2, 5)
                        .with_velocity(Velocity::new(0.9).unwrap())
                        .with_gate(NoteGate::new(0.6).unwrap()),
                ],
            },
        ));
        let mut lane = Lane::new(1, "Lead", 1);
        lane.voice = VoiceSlots {
            transpose: Some(12),
            dynamics: Some(0.75),
            feel: None,
        };
        let mut pl = Placement::new(10, 1, 0, 16);
        pl.voice = VoiceSlots {
            transpose: Some(-5),
            dynamics: Some(0.8),
            feel: None,
        };
        pl.exceptions = vec![
            // Odd step 1 exception with offset 0.8 + swing 0.35 -> carries over to even step 2.
            StepChange::events(
                1,
                vec![NoteEvent::degree(1, 4)
                    .with_offset(0.8)
                    .with_retrigger(2)
                    .with_chord(vec![ChordTone {
                        pitch: Pitch::degree(6),
                        velocity: Velocity::new(0.6).unwrap(),
                        gate: NoteGate::new(0.5).unwrap(),
                    }])],
            ),
            // Even step 2 explicit rest -> still receives swing carry-over from odd step 1 exception.
            StepChange::rest(2),
            // Even step 6 exception -> receives swing carry-over from non-exception odd step 5.
            StepChange::events(
                6,
                vec![NoteEvent::degree(6, 7).with_velocity(Velocity::new(0.95).unwrap())],
            ),
        ];
        lane.placements.push(pl);
        p.lanes.push(lane);

        let mut sec = Section::new(20, "Lift", 16);
        sec.conductor.key = Some(Key {
            root_midi: p.root_midi + 2,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
        });
        p.sections.push(sec);
        p.instances.push(SectionInstance::new(30, 20, 8));
        p.validate().unwrap();

        let score = p.compile().unwrap();
        let lane = &p.lanes[0];
        let place = &lane.placements[0];
        let mut buf = Vec::new();
        for step in 0..16_u32 {
            let mut expected: Vec<(f32, u8, f32, f32)> = Vec::new();
            for ev in score.step_events(u64::from(step)) {
                expected.push((ev.offset, ev.midi, ev.velocity, ev.gate));
                expected.extend(
                    ev.chord_tones()
                        .iter()
                        .map(|t| (ev.offset, t.midi, t.velocity, t.gate)),
                );
            }
            buf.clear();
            p.placement_notes_at(lane, place, None, 0, step, &[], &mut buf)
                .unwrap();
            let mut actual: Vec<(f32, u8, f32, f32)> = buf
                .iter()
                .map(|n| (n.offset, n.midi, n.velocity, n.gate))
                .collect();
            let by_key = |a: &(f32, u8, f32, f32), b: &(f32, u8, f32, f32)| {
                a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
            };
            expected.sort_by(by_key);
            actual.sort_by(by_key);
            assert_eq!(actual, expected, "step {step}");

            if step == 2 {
                // Step 2 has an explicit rest, so every note on step 2 is carried from step 1's exception.
                assert!(!buf.is_empty());
                assert!(buf.iter().all(|n| n.local_exception));
            }
            if step == 6 {
                // Step 6 combines carried-over non-exception from step 5 and step 6's own exception.
                assert!(buf.iter().any(|n| !n.local_exception));
                assert!(buf.iter().any(|n| n.local_exception));
            }
        }
    }
}
