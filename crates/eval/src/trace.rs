//! Pure, stateless stage-level evaluation trace and sheet-resolution provenance.
//!
//! Queries any `(lane, song_step)` or `(node, pattern_time)` through the exact same
//! stateless evaluator used by song and live compilation, distinguishing sounded steps,
//! material rests (such as masked-out steps, chance gates, or empty source slots),
//! explicit `Item::Silence` occlusions, and uncovered empty steps — along with per-stage
//! `input -> output` previews, side-input readings, exact mapped clocks, and active
//! scoped `node_overrides`.

use super::compile::{placement_step_source, push_sounding_notes, SoundingNote};
use crate::evaluate::EvaluatedEvent;
use cadence_model::params::ParamRef;
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;
use cadence_model::params::NodeParam;
use crate::evaluator::EvalContext;
use crate::evaluator::EvalMemo;
use crate::evaluator::Evaluator;
use cadence_model::material::Id;
use cadence_model::material::InstanceAt;
use cadence_model::material::MAX_DEPTH;
use cadence_model::material::MAX_NODES;
use cadence_sound::control::MAX_NOTE_CONTROLS;
use cadence_model::material::Node;
use cadence_model::material::NodeBody;
use cadence_model::material::NodeOverrideScope;
use cadence_model::material::NodeType;
use cadence_model::material::NodeValue;
use cadence_model::material::PlayedKind;
use cadence_model::material::Project;
use cadence_model::material::Sheet;
use cadence_model::material::Sheets;
use crate::arrangement::SourcePoint;
use cadence_model::material::TransformOp;
use crate::evaluator::reverse_step_i64;
use crate::evaluator::timescale_step_i64;
use crate::evaluator::timescale_window;

/// One evaluated side input sampled by a transform stage during [`Project::trace_node_chain`].
#[derive(Clone, Debug, PartialEq)]
pub struct SideInputTrace {
    /// Zero-based index inside `NodeBody::Apply::side`.
    pub input_index: usize,
    /// Human-readable input role label from [`NodeBody::source_roles`].
    pub role: &'static str,
    /// Node ID authored on the transform's side input.
    pub authored_node: Id,
    /// Effective node ID evaluated after resolving scoped `node_overrides`.
    pub effective_node: Id,
    /// Scope that substituted `authored_node -> effective_node`, if overridden.
    pub override_scope: Option<NodeOverrideScope>,
    /// Display name of `effective_node`.
    pub node_name: String,
    /// Clock time sampled on this side input.
    pub stage_time: i64,
    /// Sub-step offset of the onset that sampled this input.
    pub offset: f32,
    /// Evaluated value at `stage_time + offset` in the step's active [`EvalContext`].
    pub value: NodeValue,
}

/// One stage in a material chain trace, capturing exact before/after values and clock mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct StageTrace {
    /// Node ID authored in the material chain.
    pub authored_node: Id,
    /// Effective node ID evaluated after resolving scoped `node_overrides`.
    pub effective_node: Id,
    /// Scope that substituted `authored_node -> effective_node`, if overridden.
    pub override_scope: Option<NodeOverrideScope>,
    /// Display name of `effective_node`.
    pub node_name: String,
    /// Concise summary of `effective_node`'s body (`Notes`, `Follow`, `Arp Up ×2`, `Mask`, …).
    pub summary: String,
    /// Output type of `effective_node`.
    pub node_type: NodeType,
    /// True when this stage is a bypassed `Apply` transform passing its main input through.
    pub bypassed: bool,
    /// Clock time sampled at this stage.
    pub stage_time: i64,
    /// Evaluated value entering this stage from its active upstream input (`None` for sources).
    pub input: Option<NodeValue>,
    /// Evaluated value leaving this stage at `stage_time`.
    pub output: NodeValue,
    /// Evaluated side inputs read by this stage at `stage_time`.
    pub side_inputs: Vec<SideInputTrace>,
}

/// Why a lane did or did not sound at a queried song step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepResolution {
    /// A placement covers this step and produces one or more sounding notes.
    Sounded,
    /// A placement covers this step and its material chain evaluated, but zero notes sounded
    /// (for example: an empty source step, `Mask` / `Chance` suppression, a rest exception,
    /// or odd-step swing carrying all hits into the next step).
    MaterialRest,
    /// An explicit `Item::Silence` block occludes this lane at `song_step`, hiding any
    /// `occluded_placement` on lower sheets.
    ExplicitSilence {
        silence_id: Id,
        occluded_placement: Option<Id>,
    },
    /// No placement or explicit silence covers this lane at `song_step`.
    Empty,
}

/// Complete read-only provenance trace for one `(lane, song_step)` query.
#[derive(Clone, Debug, PartialEq)]
pub struct StepTrace {
    pub lane: Id,
    pub song_step: u32,
    pub resolution: StepResolution,
    /// Sheet that determined this step (`Song`, `Section`, or `Instance`), or `None` when `Empty`.
    pub sheet: Option<Sheet>,
    /// Owning section instance of the winning sheet item, if on a Section or Instance sheet.
    pub sheet_instance: Option<InstanceAt>,
    /// Active override scope (`Instance` or `Section`) applied to node evaluation at this step.
    pub override_scope: Option<NodeOverrideScope>,
    /// Winning placement ID when `Sounded` or `MaterialRest`.
    pub placement: Option<Id>,
    /// Root node inspected, including material beneath explicit silence.
    pub root_node: Option<Id>,
    /// Pattern clock sampled on the inspected placement.
    pub pattern_time: Option<i64>,
    /// True when a placement-local step exception replaced the chain's output at `song_step`.
    pub local_exception: bool,
    /// Resolved conductor key root MIDI note at this step.
    pub key_root_midi: u8,
    /// Resolved inherited conductor harmony degree offset applied where notes enter the chain.
    pub harmony_offset: i16,
    /// Pre-sheet stages ordered from source to output, including suppressed onsets, honoring `node_overrides`
    /// and temporal step transforms (`Shift`, `Reverse`, `TimeScale`, `Every`, `Concat`).
    pub stages: Vec<StageTrace>,
    /// Post-chain evaluated events (including per-note `Control` locks, Voice transpose/dynamics,
    /// local exceptions, and feel/swing carry-over) matching compiled playback.
    pub output_events: Vec<EvaluatedEvent>,
    /// Final MIDI sounding notes matching [`Project::compile`] and [`Project::placement_notes_at`].
    pub sounding_notes: Vec<SoundingNote>,
}

impl Evaluator<'_> {
    /// Trace exact sheet-resolution provenance and per-stage chain evaluation on `lane_id`
    /// at `song_step`, honoring scoped `node_overrides`, Conductor/Voice context, placement
    /// exceptions, swing carry-over, and `live_values`.
    pub fn trace_step(
        &self,
        lane_id: Id,
        song_step: u32,
        live_values: &[(ParamRef, f32)],
    ) -> Result<StepTrace> {
        let sheets = self.project.sheets();
        self.trace_step_with_sheets(&sheets, lane_id, song_step, live_values)
    }

    /// Same as [`Project::trace_step`], reusing a precomputed [`Sheets`] projection across
    /// multi-step queries (such as Score `Compare` overlays).
    pub fn trace_step_with_sheets(
        &self,
        sheets: &Sheets<'_>,
        lane_id: Id,
        song_step: u32,
        live_values: &[(ParamRef, f32)],
    ) -> Result<StepTrace> {
        let lane = self
            .project.lane(lane_id)
            .with_context(|| format!("Lane {lane_id} does not exist"))?;
        let step_u64 = u64::from(song_step);
        let Some(played) = sheets.at(lane_id, step_u64) else {
            let anchor = self.project.conductor_at(step_u64);
            let override_scope = self.project.override_scope_for(anchor);
            let (key_root_midi, _) = self.project.key_for(step_u64, anchor);
            let harmony_offset = self
                .project.harmony_for(step_u64, anchor)
                .and_then(|(curve, t)| {
                    self.value_inner_in(
                        curve,
                        t as f64,
                        Some(step_u64),
                        override_scope,
                        live_values,
                    )
                    .ok()
                })
                .map_or(0, |d| d.round() as i16);
            return Ok(StepTrace {
                lane: lane_id,
                song_step,
                resolution: StepResolution::Empty,
                sheet: None,
                sheet_instance: None,
                override_scope,
                placement: None,
                root_node: None,
                pattern_time: None,
                local_exception: false,
                key_root_midi,
                harmony_offset,
                stages: Vec::new(),
                output_events: Vec::new(),
                sounding_notes: Vec::new(),
            });
        };

        match &played.kind {
            PlayedKind::Silence { id: silence_id, .. } => {
                let underlying = self.project.occluded_placement_under_silence(
                    lane,
                    *silence_id,
                    played.instance,
                    song_step,
                );
                let (ctx, root_node, pattern_time, stages) = if let Some((block, place)) =
                    underlying
                        .as_ref()
                        .and_then(|b| b.as_play().map(|p| (b, p)))
                {
                    let ctx =
                        self.placement_context(place, block.home.instance(), step_u64, live_values);
                    let time = place.pattern_time(i64::from(song_step));
                    let stages = self.trace_node_chain(&ctx, place.node, time)?;
                    (ctx, Some(place.node), Some(time), stages)
                } else {
                    (
                        self.context_for(
                            step_u64,
                            self.project.conductor_at(step_u64),
                            cadence_model::material::Inheritance {
                                harmony: true,
                                feel: true,
                            },
                            live_values,
                        ),
                        None,
                        None,
                        Vec::new(),
                    )
                };
                Ok(StepTrace {
                    lane: lane_id,
                    song_step,
                    resolution: StepResolution::ExplicitSilence {
                        silence_id: *silence_id,
                        occluded_placement: underlying.as_ref().map(|b| b.id()),
                    },
                    sheet: Some(played.sheet),
                    sheet_instance: played.instance,
                    override_scope: ctx.override_scope,
                    placement: None,
                    root_node,
                    pattern_time,
                    local_exception: false,
                    key_root_midi: ctx.root_midi,
                    harmony_offset: ctx.harmony,
                    stages,
                    output_events: Vec::new(),
                    sounding_notes: Vec::new(),
                })
            }
            PlayedKind::Play(place) => {
                let owner = played.instance;
                let ctx = self.placement_context(place, owner, step_u64, live_values);
                let override_scope = ctx.override_scope;
                let pattern_time = place.pattern_time(i64::from(song_step));
                let local_step =
                    u32::try_from(i64::from(song_step) - i64::from(place.start_step)).ok();
                let local_exception =
                    local_step.is_some_and(|ls| place.exceptions.iter().any(|o| o.step == ls));

                let stages = self.trace_node_chain(&ctx, place.node, pattern_time)?;

                let mut sounding = Vec::with_capacity(4);
                self.sounding_events(
                    lane,
                    place.node,
                    place.context,
                    Some(place.id),
                    &place.voice,
                    song_step % 2 == 1,
                    placement_step_source(place, owner, song_step),
                    (song_step > played.from)
                        .then(|| placement_step_source(place, owner, song_step - 1)),
                    live_values,
                    &mut sounding,
                )?;
                let output_events: Vec<EvaluatedEvent> = sounding
                    .iter()
                    .map(|s| {
                        let mut ev = s.event.clone();
                        ev.set_offset_clamped(s.offset);
                        EvaluatedEvent {
                            offset: s.offset,
                            event: ev,
                            controls: s.controls.clone(),
                        }
                    })
                    .collect();
                let mut sounding_notes = Vec::with_capacity(sounding.len());
                push_sounding_notes(sounding, &mut sounding_notes);

                let resolution = if sounding_notes.is_empty() {
                    StepResolution::MaterialRest
                } else {
                    StepResolution::Sounded
                };

                Ok(StepTrace {
                    lane: lane_id,
                    song_step,
                    resolution,
                    sheet: Some(played.sheet),
                    sheet_instance: owner,
                    override_scope,
                    placement: Some(place.id),
                    root_node: Some(place.node),
                    pattern_time: Some(pattern_time),
                    local_exception,
                    key_root_midi: ctx.root_midi,
                    harmony_offset: ctx.harmony,
                    stages,
                    output_events,
                    sounding_notes,
                })
            }
        }
    }
}

/// Resolved immediate child inputs and mapped clocks for a single stage in the material DAG.
/// Shared by both [`Project::trace_node_chain`] and [`Project::trace_source_tree`] so temporal
/// step-mapping (`Shift`, `Reverse`, `TimeScale`, `Every`, `Concat`, `Bypass`) lives once.
struct StageChildren {
    bypassed: bool,
    /// Primary upstream step followed by [`Project::trace_node_chain`].
    chain_next: Option<(Id, i64)>,
    /// Side inputs sampled by this stage `(role_static, authored_side_id, stage_time)`.
    chain_sides: Vec<(&'static str, Id, i64)>,
    /// Full set of child branches traced by [`Project::trace_source_tree`] `(authored_id, role, stage_time)`.
    tree_children: Vec<(Id, String, i64)>,
}

impl Evaluator<'_> {
    fn resolve_stage_children_memoized(
        &self,
        ctx: &EvalContext<'_>,
        effective_node: Id,
        node: &Node,
        stage_time: i64,
        memo: &mut EvalMemo,
    ) -> Result<StageChildren> {
        match &node.body {
            NodeBody::Notes { .. }
            | NodeBody::Rhythm { .. }
            | NodeBody::Values { .. }
            | NodeBody::SeededValues { .. }
            | NodeBody::Euclidean { .. } => Ok(StageChildren {
                bypassed: false,
                chain_next: None,
                chain_sides: Vec::new(),
                tree_children: Vec::new(),
            }),
            NodeBody::Variation { base, .. } => Ok(StageChildren {
                bypassed: false,
                chain_next: Some((*base, stage_time)),
                chain_sides: Vec::new(),
                tree_children: vec![(*base, "Base".into(), stage_time)],
            }),
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                let roles = node.body.source_roles();
                let role_for_side =
                    |idx: usize| roles.get(1 + idx).map_or("Side", |(_, role)| *role);
                if *bypassed && op.can_bypass() {
                    let chain_sides = side
                        .iter()
                        .enumerate()
                        .map(|(idx, &s)| (role_for_side(idx), s, stage_time))
                        .collect();
                    return Ok(StageChildren {
                        bypassed: true,
                        chain_next: Some((*main, stage_time)),
                        chain_sides,
                        tree_children: vec![(*main, "Bypassed".into(), stage_time)],
                    });
                }
                match op {
                    TransformOp::Shift { steps } => {
                        let shift = self
                            .effective_node_param(
                                ctx,
                                effective_node,
                                NodeParam::ShiftSteps,
                                *steps as f32,
                            )
                            .round() as i32;
                        let up_time = stage_time - i64::from(shift);
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, up_time)),
                            chain_sides: Vec::new(),
                            tree_children: vec![(*main, "Shifted".into(), up_time)],
                        })
                    }
                    TransformOp::Reverse => {
                        let period = self.cached_node_period(ctx.override_scope, *main, memo)?;
                        let up_time = reverse_step_i64(stage_time, period);
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, up_time)),
                            chain_sides: Vec::new(),
                            tree_children: vec![(*main, "Reversed".into(), up_time)],
                        })
                    }
                    TransformOp::TimeScale { num, den } => {
                        let nominal = timescale_step_i64(stage_time, *num, *den);
                        let mut contributing = Vec::new();
                        if self.cached_node_type(ctx.override_scope, *main, memo)?
                            == NodeType::Notes
                        {
                            let (_, start, end, first, last) =
                                timescale_window(stage_time, *num, *den);
                            for step in first..=last {
                                let value = self.evaluate_memoized(ctx, *main, step, 1, memo)?;
                                if value.notes().is_some_and(|notes| {
                                    notes.iter().any(|n| {
                                        crate::evaluator::in_timescale_window(
                                            step as f64 + f64::from(n.offset()),
                                            start,
                                            end,
                                        )
                                    })
                                }) {
                                    contributing.push((*main, "Time-scaled".into(), step));
                                }
                            }
                        }
                        if contributing.is_empty() {
                            contributing.push((*main, "Time-scaled".into(), nominal));
                        }
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, contributing[0].2)),
                            chain_sides: Vec::new(),
                            tree_children: contributing,
                        })
                    }
                    TransformOp::Every { interval } => {
                        let alt = *side
                            .first()
                            .context("Every transform requires an alternative side node")?;
                        let chosen = self.resolve_every_target_memoized(
                            ctx.override_scope,
                            *interval,
                            *main,
                            alt,
                            stage_time,
                            memo,
                        )?;
                        let chain_sides = vec![(role_for_side(0), alt, stage_time)];
                        let tree_children = roles
                            .into_iter()
                            .map(|(child, role)| (child, role.into(), stage_time))
                            .collect();
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((chosen, stage_time)),
                            chain_sides,
                            tree_children,
                        })
                    }
                    TransformOp::Concat => {
                        let (chosen, rem) = self.resolve_concat_step_memoized(
                            ctx.override_scope,
                            *main,
                            side,
                            stage_time,
                            memo,
                        )?;
                        let child_times = self.concat_child_times_in(
                            ctx.override_scope,
                            *main,
                            side,
                            stage_time,
                        )?;
                        let chain_sides = side
                            .iter()
                            .enumerate()
                            .map(|(idx, &s)| {
                                let s_time =
                                    child_times.get(1 + idx).map_or(stage_time, |(_, t)| *t);
                                (role_for_side(idx), s, s_time)
                            })
                            .collect();
                        let tree_children = child_times
                            .into_iter()
                            .map(|(child, child_time)| (child, "Concat".into(), child_time))
                            .collect();
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((chosen, rem)),
                            chain_sides,
                            tree_children,
                        })
                    }
                    TransformOp::Arp { .. } => {
                        let mut inputs = Vec::new();
                        self.visit_arp_tones(ctx, node, stage_time, 0, memo, |tone, _, _| {
                            if !inputs.contains(&tone.source_step) {
                                inputs.push(tone.source_step);
                            }
                        })?;
                        if inputs.is_empty() {
                            inputs.push(stage_time);
                        }
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, inputs[0])),
                            chain_sides: Vec::new(),
                            tree_children: inputs
                                .into_iter()
                                .map(|step| (*main, "Arp chord".into(), step))
                                .collect(),
                        })
                    }
                    TransformOp::Control { target } => {
                        let mut tree_children = vec![(*main, "Notes".into(), stage_time)];
                        if let Some(&ctrl) = side.first() {
                            tree_children.push((ctrl, format!("Control {target}"), stage_time));
                        }
                        let chain_sides = side
                            .iter()
                            .enumerate()
                            .map(|(idx, &s)| (role_for_side(idx), s, stage_time))
                            .collect();
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, stage_time)),
                            chain_sides,
                            tree_children,
                        })
                    }
                    TransformOp::Swing { amount } => {
                        let mut tree_children = vec![(
                            *main,
                            roles.first().map_or("Notes", |(_, r)| *r).to_string(),
                            stage_time,
                        )];
                        if stage_time.rem_euclid(2) == 0 {
                            if let Some(prev_ctx) =
                                self.prev_step_eval_context(ctx, *main, stage_time)
                            {
                                let prev_shift = self
                                    .effective_node_param(
                                        &prev_ctx,
                                        effective_node,
                                        NodeParam::SwingAmount,
                                        *amount,
                                    )
                                    .clamp(
                                        *cadence_model::material::SWING_AMOUNT.start(),
                                        *cadence_model::material::SWING_AMOUNT.end(),
                                    );
                                if prev_shift > 0.0 {
                                    let mut prev = Vec::with_capacity(4);
                                    self.evaluate_notes_events_memoized(
                                        &prev_ctx,
                                        *main,
                                        stage_time - 1,
                                        1,
                                        memo,
                                        &mut prev,
                                    )?;
                                    if prev.iter().any(|ev| {
                                        f64::from(ev.offset) + f64::from(prev_shift) >= 1.0
                                    }) {
                                        tree_children.push((
                                            *main,
                                            "Swing carry-over".into(),
                                            stage_time - 1,
                                        ));
                                    }
                                }
                            }
                        }
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, stage_time)),
                            chain_sides: Vec::new(),
                            tree_children,
                        })
                    }
                    TransformOp::Ratchet { count } => {
                        let mut tree_children = vec![(
                            *main,
                            roles.first().map_or("Notes", |(_, r)| *r).to_string(),
                            stage_time,
                        )];
                        if let Some(prev_ctx) = self.prev_step_eval_context(ctx, *main, stage_time)
                        {
                            let prev_n = (self
                                .effective_node_param(
                                    &prev_ctx,
                                    effective_node,
                                    NodeParam::RatchetCount,
                                    f32::from(*count),
                                )
                                .round() as i32)
                                .clamp(
                                    i32::from(*cadence_model::material::RATCHET_COUNT.start()),
                                    i32::from(*cadence_model::material::RATCHET_COUNT.end()),
                                ) as u8;
                            if prev_n > 1 {
                                let mut prev = Vec::with_capacity(4);
                                self.evaluate_notes_events_memoized(
                                    &prev_ctx,
                                    *main,
                                    stage_time - 1,
                                    1,
                                    memo,
                                    &mut prev,
                                )?;
                                if prev.iter().any(|ev| {
                                    f64::from(ev.offset) + f64::from(prev_n - 1) / f64::from(prev_n)
                                        >= 1.0
                                }) {
                                    tree_children.push((
                                        *main,
                                        "Ratchet carry-over".into(),
                                        stage_time - 1,
                                    ));
                                }
                            }
                        }
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, stage_time)),
                            chain_sides: Vec::new(),
                            tree_children,
                        })
                    }
                    TransformOp::Follow
                    | TransformOp::Mask
                    | TransformOp::Transpose { .. }
                    | TransformOp::Velocity { .. }
                    | TransformOp::Shape
                    | TransformOp::NotesFromValues { .. }
                    | TransformOp::Chance { .. }
                    | TransformOp::RangeFold { .. }
                    | TransformOp::Stack => {
                        let chain_sides = side
                            .iter()
                            .enumerate()
                            .map(|(idx, &s)| (role_for_side(idx), s, stage_time))
                            .collect();
                        let tree_children = roles
                            .into_iter()
                            .map(|(child, role)| (child, role.into(), stage_time))
                            .collect();
                        Ok(StageChildren {
                            bypassed: false,
                            chain_next: Some((*main, stage_time)),
                            chain_sides,
                            tree_children,
                        })
                    }
                }
            }
        }
    }

    /// Trace every active stage along the primary chain ending at `root_node` at `time` in `ctx`,
    /// returning stages ordered from root source to `root_node`.
    pub fn trace_node_chain(
        &self,
        ctx: &EvalContext<'_>,
        root_node: Id,
        time: i64,
    ) -> Result<Vec<StageTrace>> {
        let mut memo = EvalMemo::default();
        let mut stages = Vec::new();
        let mut pending = vec![(root_node, time, 0usize)];
        let mut visited = HashSet::new();

        while let Some((authored_node, stage_time, depth)) = pending.pop() {
            let (effective_node, override_scope) =
                self.project.resolve_node_override(ctx.override_scope, authored_node);
            if !visited.insert((effective_node, stage_time)) {
                continue;
            }
            ensure!(
                visited.len() <= MAX_NODES,
                "Trace exceeds the material graph limit"
            );
            ensure!(
                depth < MAX_DEPTH,
                "Stage trace exceeds dependency depth {MAX_DEPTH}"
            );
            let node = self
                .project.node(effective_node)
                .with_context(|| format!("Missing node {effective_node}"))?;
            let node_type = self.cached_node_type(ctx.override_scope, effective_node, &mut memo)?;
            let output = self.evaluate_memoized(ctx, effective_node, stage_time, 0, &mut memo)?;
            let children = self.resolve_stage_children_memoized(
                ctx,
                effective_node,
                node,
                stage_time,
                &mut memo,
            )?;

            let input = match children.chain_next {
                Some((up_node, up_time)) => {
                    Some(self.evaluate_memoized(ctx, up_node, up_time, 1, &mut memo)?)
                }
                None => None,
            };

            let mut side_inputs = Vec::with_capacity(children.chain_sides.len());
            for (input_index, (role, authored_side, side_time)) in
                children.chain_sides.into_iter().enumerate()
            {
                let (effective_side, side_scope) =
                    self.project.resolve_node_override(ctx.override_scope, authored_side);
                let side_name = self
                    .project.node(effective_side)
                    .map_or_else(|| format!("Node {effective_side}"), |n| n.display_name());
                let mut record = |offset, value| {
                    side_inputs.push(SideInputTrace {
                        input_index,
                        role,
                        authored_node: authored_side,
                        effective_node: effective_side,
                        override_scope: side_scope,
                        node_name: side_name.clone(),
                        stage_time: side_time,
                        offset,
                        value,
                    })
                };
                if !children.bypassed
                    && matches!(
                        node.body,
                        NodeBody::Apply {
                            op: TransformOp::Control { .. },
                            ..
                        }
                    )
                {
                    // The stage appends its own sample after any incoming controls.
                    // Each note in a ratchet may sample a different curve position.
                    let mut events = Vec::new();
                    self.evaluate_notes_events_memoized(
                        ctx,
                        effective_node,
                        stage_time,
                        0,
                        &mut memo,
                        &mut events,
                    )?;
                    for event in events {
                        if let Some((_, sample)) = event.controls.last() {
                            record(event.offset, NodeValue::Value(*sample));
                        }
                    }
                } else {
                    record(
                        0.0,
                        self.evaluate_memoized(ctx, effective_side, side_time, 1, &mut memo)?,
                    );
                }
            }

            stages.push(StageTrace {
                authored_node,
                effective_node,
                override_scope,
                node_name: node.display_name(),
                summary: node.body.summary(),
                node_type,
                bypassed: children.bypassed,
                stage_time,
                input,
                output,
                side_inputs,
            });
            if matches!(
                node.body,
                NodeBody::Apply {
                    op: TransformOp::TimeScale { .. }
                        | TransformOp::Arp { .. }
                        | TransformOp::Swing { .. }
                        | TransformOp::Ratchet { .. },
                    ..
                }
            ) {
                pending.extend(
                    children
                        .tree_children
                        .into_iter()
                        .map(|(id, _, step)| (id, step, depth + 1)),
                );
            } else if let Some((id, step)) = children.chain_next {
                pending.push((id, step, depth + 1));
            }
        }

        stages.reverse();
        Ok(stages)
    }

    /// Inspect each participating stage at its own local step. A shared
    /// node may have several readers at different phases. Equal clocks
    /// share one reading and one evaluator cache for this traversal.
    ///
    /// Unlike source provenance, a meter ignores unchosen alternatives and
    /// bypassed inputs. A sampled rest is still reported to the visitor.
    pub fn visit_material_step(
        &self,
        ctx: &EvalContext<'_>,
        root: Id,
        time: i64,
        mut visit: impl FnMut(Id, &NodeValue),
    ) -> Result<()> {
        let mut memo = EvalMemo::default();
        let mut seen = HashSet::new();
        let mut pending = vec![(root, time, 0usize)];
        while let Some((source, at, depth)) = pending.pop() {
            let (id, _) = self.project.resolve_node_override(ctx.override_scope, source);
            if !seen.insert((id, at)) {
                continue;
            }
            ensure!(
                seen.len() <= MAX_NODES,
                "Material step exceeds the graph limit"
            );
            ensure!(depth < MAX_DEPTH, "Material step exceeds the depth limit");
            let node = self.project.node(id).context("Material stage missing")?;
            let value = self.evaluate_memoized(ctx, id, at, 0, &mut memo)?;
            visit(id, &value);
            let children = self.resolve_stage_children_memoized(ctx, id, node, at, &mut memo)?;
            if matches!(
                node.body,
                NodeBody::Apply {
                    op: TransformOp::Every { .. } | TransformOp::Concat,
                    ..
                }
            ) {
                if let Some((chosen, step)) = children.chain_next {
                    pending.push((chosen, step, depth + 1));
                }
            } else {
                pending.extend(
                    children
                        .tree_children
                        .into_iter()
                        .map(|(child, _, step)| (child, step, depth + 1)),
                );
            }
        }
        Ok(())
    }

    /// Recursively trace the full retained source DAG behind `(root_node, time)` under `ctx`,
    /// sharing exact temporal clock-mapping and `override_scope` resolution with
    /// [`Project::trace_node_chain`].
    pub(crate) fn trace_source_tree(
        &self,
        ctx: &EvalContext<'_>,
        root_node: Id,
        time: i64,
        displaced: bool,
    ) -> Result<Vec<SourcePoint>> {
        let mut memo = EvalMemo::default();
        let mut visited = HashSet::new();
        let mut sources = Vec::new();
        self.trace_source_tree_rec(
            ctx,
            root_node,
            None,
            "Material",
            0,
            time,
            displaced,
            &mut visited,
            &mut memo,
            &mut sources,
        )?;
        Ok(sources)
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_source_tree_rec(
        &self,
        ctx: &EvalContext<'_>,
        authored_node: Id,
        parent: Option<Id>,
        role: &str,
        depth: usize,
        time: i64,
        displaced: bool,
        visited: &mut HashSet<(Id, i64)>,
        memo: &mut EvalMemo,
        sources: &mut Vec<SourcePoint>,
    ) -> Result<()> {
        ensure!(depth < MAX_DEPTH, "Source trace exceeds dependency depth");
        ensure!(
            sources.len() < (MAX_NODES * 2 + 1) * (MAX_NOTE_CONTROLS + 1),
            "Source trace exceeds node budget"
        );
        let (node, _) = self.project.resolve_node_override(ctx.override_scope, authored_node);
        let definition = self.project.node(node).context("Source node missing")?;
        let period = self.project.editor_period(node)?;
        let reference_only = !visited.insert((node, time));
        let step = i128::from(time).rem_euclid(period as i128) as usize;
        sources.push(SourcePoint {
            node,
            parent,
            role: role.into(),
            depth,
            time,
            step,
            period,
            value: self.evaluate_memoized(ctx, node, time, 0, memo)?,
            displaced,
            reference_only,
        });
        if reference_only {
            return Ok(());
        }
        let children = self.resolve_stage_children_memoized(ctx, node, definition, time, memo)?;
        for (child, child_role, child_time) in children.tree_children {
            self.trace_source_tree_rec(
                ctx,
                child,
                Some(node),
                &child_role,
                depth + 1,
                child_time,
                displaced,
                visited,
                memo,
                sources,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_music::event::NoteGate;
    use cadence_music::event::Velocity;
    use cadence_model::material::{
        ArpMode, Edit, Item, Lane, LiveFlags, Modulation, Node, NodeBody, Placement, Section,
        SectionInstance, ValuePoint, ValueUnit,
    };
    use cadence_sound::mixer::Rack;
    use cadence_music::event::ChordTone;
    use cadence_music::event::NoteEvent;
    use cadence_music::event::Pitch;
    use cadence_music::event::StepChange;
    use cadence_sound::rack::RackParam;
    use cadence_sound::mixer::ValueMode;
    use cadence_playback::playback::{pattern_playback, PlaybackClock, PlaybackRequest, PlaybackScope};
    use cadence_sound::rack::RackPatch;
    use cadence_model::take::diff_project_edits;

    /// Build a reusable two-visit (`Build I` + `Build II`) song matching the shared
    /// upstream `Chord Cell` + `Harmony` -> `Pad Chords (Follow)` + `Arp Shimmer (Mask(Arp))`
    /// topology, plus an explicit `Item::Silence` occlusion in `Build II`.
    fn shared_chord_two_visit_project() -> Project {
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps: Build I at 0..32, Build II at 32..64
        p.root_midi = 60; // C4
        p.scale = vec![0, 2, 4, 5, 7, 9, 11]; // C major

        p.racks
            .push(Rack::voice(10, "Lush Pad", RackPatch::default_synth()));
        p.racks
            .push(Rack::voice(11, "Arp Shimmer", RackPatch::default_synth()));

        // Node 1: Chord Cell (held C-E-G triad for 4 steps, repeating every 4 steps).
        p.nodes.push(Node::named(
            1,
            "Chord Cell",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(4.0).unwrap())
                    .with_chord(vec![
                        ChordTone {
                            pitch: Pitch::degree(3),
                            velocity: Velocity::new(0.75).unwrap(),
                            gate: NoteGate::new(4.0).unwrap(),
                        },
                        ChordTone {
                            pitch: Pitch::degree(5),
                            velocity: Velocity::new(0.70).unwrap(),
                            gate: NoteGate::new(4.0).unwrap(),
                        },
                    ])
                    .unwrap()],
            },
        ));
        // Node 2: Harmony (0 degrees on steps 0..4, +2 degrees on steps 4..8).
        p.nodes.push(Node::named(
            2,
            "Harmony",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 8,
                mode: ValueMode::Hold,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.0,
                    },
                    ValuePoint {
                        step: 4,
                        value: 2.0,
                    },
                ],
            },
        ));
        // Node 3: Pad Chords = Follow(Chord Cell, Harmony).
        p.nodes.push(Node::named(
            3,
            "Pad Chords",
            NodeBody::Apply {
                op: TransformOp::Follow,
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        ));
        // Node 4: Sparkle Arp = Arp(Up, rate=1) over Pad Chords.
        p.nodes.push(Node::named(
            4,
            "Sparkle Arp",
            NodeBody::Apply {
                op: TransformOp::Arp {
                    mode: ArpMode::Up,
                    rate: 1,
                },
                bypassed: false,
                main: 3,
                side: Vec::new(),
            },
        ));
        // Node 5: Rhythm Gate ([T, T, T, F] -> step 3 is a MaterialRest).
        p.nodes.push(Node::named(
            5,
            "Rhythm Gate",
            NodeBody::Rhythm {
                steps: vec![true, true, true, false],
            },
        ));
        // Node 6: Arp Shimmer = Mask(Sparkle Arp, Rhythm Gate).
        p.nodes.push(Node::named(
            6,
            "Arp Shimmer",
            NodeBody::Apply {
                op: TransformOp::Mask,
                bypassed: false,
                main: 4,
                side: vec![5],
            },
        ));

        p.lanes.push(Lane::new(20, "Lush Pad", 10));
        p.lanes.push(Lane::new(21, "Arp Shimmer", 11));

        // Shared `Build` section (32 steps = 2 bars) placed twice: Build I (0..32) and Build II (32..64).
        let mut build = Section::new(30, "Build", 32);
        build.items.push(Item::Play {
            lane: 20,
            placement: Placement::in_section(100, 3, 0, 32),
        });
        build.items.push(Item::Play {
            lane: 21,
            placement: Placement::in_section(101, 6, 0, 24),
        });
        p.sections.push(build);

        let build_1 = SectionInstance::new(40, 30, 0);
        let mut build_2 = SectionInstance::new(41, 30, 32);
        // Explicit Silence on Arp Shimmer at Build II local steps 16..20 (song steps 48..52),
        // occluding section placement 101.
        build_2.overrides.push(Item::Silence {
            id: 102,
            lane: 21,
            start_step: 16,
            length_steps: 4,
        });
        p.instances.push(build_1);
        p.instances.push(build_2);
        p.validate().unwrap();
        p
    }

    #[test]
    fn instance_and_section_node_overrides_propagate_across_branches_with_gc_and_precedence() {
        let mut p = shared_chord_two_visit_project();

        // Unnamed visit-local replacement for Chord Cell (degree 4 triad: F-A-C in C major).
        let chord_alt_id = 50;
        let chord_alt = Node::new(
            chord_alt_id,
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 4)
                    .with_velocity(Velocity::new(0.85).unwrap())
                    .with_gate(NoteGate::new(4.0).unwrap())
                    .with_chord(vec![
                        ChordTone {
                            pitch: Pitch::degree(6),
                            velocity: Velocity::new(0.8).unwrap(),
                            gate: NoteGate::new(4.0).unwrap(),
                        },
                        ChordTone {
                            pitch: Pitch::degree(8),
                            velocity: Velocity::new(0.75).unwrap(),
                            gate: NoteGate::new(4.0).unwrap(),
                        },
                    ])
                    .unwrap()],
            },
        );
        // Apply unnamed replacement + Build II instance override atomically.
        let compiled = p
            .apply_transaction(&[
                Edit::PutNode { node: chord_alt },
                Edit::SetInstanceNodeOverride {
                    instance: 41,
                    target: 1,
                    replacement: Some(chord_alt_id),
                },
            ])
            .unwrap();

        // Unnamed replacement must survive GC and appear in pointer counts & consumers.
        assert!(p.node(chord_alt_id).is_some());
        assert!(p.node_in_use(chord_alt_id));
        assert!(p
            .consumers(chord_alt_id)
            .iter()
            .any(|c| c.kind == "instance" && c.id == 41));

        // Build I (step 0) still plays original C4-E4-G4 (60, 64, 67) on Pad and C4 (60) on Arp.
        let pad_b1 = p.trace_step(20, 0, &[]).unwrap();
        let pad_b1_midis: Vec<u8> = pad_b1.sounding_notes.iter().map(|n| n.midi).collect();
        assert_eq!(pad_b1_midis, vec![60, 64, 67]);
        let arp_b1 = p.trace_step(21, 0, &[]).unwrap();
        assert_eq!(
            arp_b1
                .sounding_notes
                .iter()
                .map(|n| n.midi)
                .collect::<Vec<_>>(),
            vec![60]
        );
        assert_eq!(pad_b1.stages[0].authored_node, 1);
        assert_eq!(pad_b1.stages[0].effective_node, 1);
        assert_eq!(pad_b1.stages[0].override_scope, None);

        // Build II (step 32) propagates the single Chord Cell override to BOTH Lush Pad AND Arp Shimmer!
        let pad_b2 = p.trace_step(20, 32, &[]).unwrap();
        let pad_b2_midis: Vec<u8> = pad_b2.sounding_notes.iter().map(|n| n.midi).collect();
        assert_eq!(pad_b2_midis, vec![65, 69, 72]); // F4, A4, C5
        assert_eq!(pad_b2.stages[0].authored_node, 1);
        assert_eq!(pad_b2.stages[0].effective_node, chord_alt_id);
        assert_eq!(
            pad_b2.stages[0].override_scope,
            Some(NodeOverrideScope::Instance(41))
        );

        let arp_b2 = p.trace_step(21, 32, &[]).unwrap();
        assert_eq!(
            arp_b2
                .sounding_notes
                .iter()
                .map(|n| n.midi)
                .collect::<Vec<_>>(),
            vec![65] // F4
        );
        assert_eq!(arp_b2.stages[0].authored_node, 1);
        assert_eq!(arp_b2.stages[0].effective_node, chord_alt_id);
        assert_eq!(
            arp_b2.stages[0].override_scope,
            Some(NodeOverrideScope::Instance(41))
        );

        // Compiled score matches `trace_step` bit-for-bit at every step on both lanes.
        let sheets = p.sheets();
        for lane_id in [20u64, 21u64] {
            for step in 0..64u32 {
                let trace = p
                    .trace_step_with_sheets(&sheets, lane_id, step, &[])
                    .unwrap();
                let mut compiled_midis: Vec<u8> = Vec::new();
                for ev in compiled.step_events(u64::from(step)) {
                    if ev.lane_id == Some(lane_id) {
                        compiled_midis.push(ev.midi);
                        for tone in ev.chord_tones() {
                            compiled_midis.push(tone.midi);
                        }
                    }
                }
                let trace_midis: Vec<u8> = trace.sounding_notes.iter().map(|n| n.midi).collect();
                assert_eq!(
                    trace_midis, compiled_midis,
                    "trace_step vs compile mismatch on lane {lane_id} step {step}"
                );
            }
        }

        // Playback cursor projection hits `chord_alt_id` during Build II and `1` during Build I.
        let pb_b2_alt = pattern_playback(
            &p,
            &LiveFlags::default(),
            PlaybackRequest {
                node: chord_alt_id,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 32.0 },
            },
        )
        .unwrap();
        assert!(
            !pb_b2_alt.markers.is_empty(),
            "overridden replacement node must receive live playhead markers in Build II"
        );
        let pb_b2_orig = pattern_playback(
            &p,
            &LiveFlags::default(),
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 32.0 },
            },
        )
        .unwrap();
        assert!(
            pb_b2_orig.markers.is_empty(),
            "shadowed original node must not emit spurious playhead markers in Build II"
        );

        // Section vs Instance precedence on Harmony side input:
        // Section overrides Harmony (2) -> +1 deg (51); Build II overrides Harmony (2) -> +3 deg (52).
        let harm_sec = Node::named(
            51,
            "Build Harmony",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 1.0,
                }],
            },
        );
        let harm_inst = Node::named(
            52,
            "Build II Harmony",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 3.0,
                }],
            },
        );
        p.apply_transaction(&[
            Edit::PutNode { node: harm_sec },
            Edit::PutNode { node: harm_inst },
            Edit::SetSectionNodeOverride {
                section: 30,
                target: 2,
                replacement: Some(51),
            },
            Edit::SetInstanceNodeOverride {
                instance: 41,
                target: 2,
                replacement: Some(52),
            },
        ])
        .unwrap();

        // Build I uses Section override (+1 deg: C4 -> D4 = 62) and records Section scope on Follow side input.
        let b1 = p.trace_step(20, 0, &[]).unwrap();
        assert_eq!(b1.sounding_notes[0].midi, 62);
        let follow_b1 = &b1.stages[1];
        assert_eq!(follow_b1.side_inputs.len(), 1);
        assert_eq!(follow_b1.side_inputs[0].authored_node, 2);
        assert_eq!(follow_b1.side_inputs[0].effective_node, 51);
        assert_eq!(
            follow_b1.side_inputs[0].override_scope,
            Some(NodeOverrideScope::Section(30))
        );
        assert_eq!(follow_b1.side_inputs[0].value, NodeValue::Value(1.0));

        // Build II uses Instance override (+3 deg on F4-A4-C5 -> B4-D5-F5: 71, 74, 77).
        let b2 = p.trace_step(20, 32, &[]).unwrap();
        assert_eq!(
            b2.sounding_notes.iter().map(|n| n.midi).collect::<Vec<_>>(),
            vec![71, 74, 77]
        );
        let follow_b2 = &b2.stages[1];
        assert_eq!(follow_b2.side_inputs[0].authored_node, 2);
        assert_eq!(follow_b2.side_inputs[0].effective_node, 52);
        assert_eq!(
            follow_b2.side_inputs[0].override_scope,
            Some(NodeOverrideScope::Instance(41))
        );
        assert_eq!(follow_b2.side_inputs[0].value, NodeValue::Value(3.0));

        // Take diff round-trips Section and Instance node_overrides cleanly.
        let before = shared_chord_two_visit_project();
        let diff_edits = diff_project_edits(&before, &p);
        let mut replayed = before.clone();
        replayed.apply_transaction(&diff_edits).unwrap();
        assert_eq!(replayed.sections, p.sections);
        assert_eq!(replayed.instances, p.instances);

        // Removing an in-use replacement node is rejected.
        assert!(p
            .clone()
            .apply(Edit::RemoveNode { id: chord_alt_id })
            .is_err());

        // Clearing Build II's override automatically GCs the unnamed replacement node!
        p.apply(Edit::SetInstanceNodeOverride {
            instance: 41,
            target: 1,
            replacement: None,
        })
        .unwrap();
        assert!(
            p.node(chord_alt_id).is_none(),
            "clearing override must garbage-collect orphaned unnamed replacement"
        );
    }

    #[test]
    fn node_override_validation_rejects_cycles_mismatches_and_prunes_removed_targets() {
        let mut p = shared_chord_two_visit_project();

        // Self-override rejected.
        assert!(p
            .clone()
            .apply(Edit::SetSectionNodeOverride {
                section: 30,
                target: 1,
                replacement: Some(1),
            })
            .is_err());

        // Missing replacement rejected.
        assert!(p
            .clone()
            .apply(Edit::SetSectionNodeOverride {
                section: 30,
                target: 1,
                replacement: Some(999),
            })
            .is_err());

        // Type mismatch (Notes vs Rhythm, and Degrees vs Normalized) rejected.
        assert!(p
            .clone()
            .apply(Edit::SetSectionNodeOverride {
                section: 30,
                target: 1,
                replacement: Some(5),
            })
            .is_err());
        let norm_curve = Node::named(
            60,
            "Norm",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.5,
                }],
            },
        );
        p.apply(Edit::PutNode { node: norm_curve }).unwrap();
        assert!(p
            .clone()
            .apply(Edit::SetSectionNodeOverride {
                section: 30,
                target: 2,
                replacement: Some(60),
            })
            .is_err());

        // Duplicate targets on one Section rejected.
        let mut dup = p.clone();
        dup.sections[0].node_overrides = vec![(1, 3), (1, 4)];
        assert!(dup.validate().is_err());

        // Graph-induced cycle: Pad Chords (3) depends on Chord Cell (1); overriding 1 -> 3 cycles!
        assert!(p
            .clone()
            .apply(Edit::SetInstanceNodeOverride {
                instance: 41,
                target: 1,
                replacement: Some(3),
            })
            .is_err());

        // Direct mutual override cycle: A -> B and B -> A rejected.
        let extra_a = Node::named(
            61,
            "ExtraA",
            NodeBody::Rhythm {
                steps: vec![true, false],
            },
        );
        let extra_b = Node::named(
            62,
            "ExtraB",
            NodeBody::Rhythm {
                steps: vec![false, true],
            },
        );
        p.apply_transaction(&[
            Edit::PutNode { node: extra_a },
            Edit::PutNode { node: extra_b },
        ])
        .unwrap();
        assert!(p
            .clone()
            .apply_transaction(&[
                Edit::SetSectionNodeOverride {
                    section: 30,
                    target: 61,
                    replacement: Some(62),
                },
                Edit::SetSectionNodeOverride {
                    section: 30,
                    target: 62,
                    replacement: Some(61),
                },
            ])
            .is_err());

        // Cross-scope cycle: Section maps 61 -> 62, Instance maps 62 -> Shift(61) (node 63).
        let wrap_61 = Node::named(
            63,
            "ShiftExtraA",
            NodeBody::Apply {
                op: TransformOp::Shift { steps: 1 },
                bypassed: false,
                main: 61,
                side: Vec::new(),
            },
        );
        p.apply(Edit::PutNode { node: wrap_61 }).unwrap();
        assert!(p
            .clone()
            .apply_transaction(&[
                Edit::SetSectionNodeOverride {
                    section: 30,
                    target: 61,
                    replacement: Some(62),
                },
                Edit::SetInstanceNodeOverride {
                    instance: 41,
                    target: 62,
                    replacement: Some(63),
                },
            ])
            .is_err());

        // Removing an unused target prunes its override and GCs an unnamed replacement.
        let unused_target = Node::named(
            70,
            "UnusedTarget",
            NodeBody::Rhythm {
                steps: vec![true, true],
            },
        );
        let unnamed_rep = Node::new(
            71,
            NodeBody::Rhythm {
                steps: vec![false, true],
            },
        );
        p.apply_transaction(&[
            Edit::PutNode {
                node: unused_target,
            },
            Edit::PutNode { node: unnamed_rep },
            Edit::SetSectionNodeOverride {
                section: 30,
                target: 70,
                replacement: Some(71),
            },
        ])
        .unwrap();
        assert!(p.node(71).is_some());
        p.apply(Edit::RemoveNode { id: 70 }).unwrap();
        assert!(p.sections[0].node_overrides.is_empty());
        assert!(
            p.node(71).is_none(),
            "pruned target override must allow GC of orphaned unnamed replacement"
        );
    }

    #[test]
    fn node_overrides_affect_global_modulations_and_inheritance_opt_out() {
        let mut p = shared_chord_two_visit_project();
        // Global cutoff modulation reading curve 80 (0.2), overridden in Build II to curve 81 (0.9).
        let cutoff_a = Node::named(
            80,
            "SweepLow",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.2,
                }],
            },
        );
        let cutoff_b = Node::named(
            81,
            "SweepHigh",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.9,
                }],
            },
        );
        let cutoff_addr = ParamRef::Rack {
            rack: 10,
            param: RackParam::Cutoff,
        };
        let compiled = p
            .apply_transaction(&[
                Edit::PutNode { node: cutoff_a },
                Edit::PutNode { node: cutoff_b },
                Edit::PutModulation {
                    modulation: Modulation {
                        id: 1,
                        name: "Cutoff Sweep".into(),
                        target: cutoff_addr,
                        node: 80,
                    },
                },
                Edit::SetInstanceNodeOverride {
                    instance: 41,
                    target: 80,
                    replacement: Some(81),
                },
            ])
            .unwrap();
        let lane = compiled
            .mod_lanes
            .iter()
            .find(|l| l.rack_idx == 0)
            .expect("cutoff mod lane");
        assert!((lane.values[0] - 0.2).abs() < 1e-4);
        assert!((lane.values[32] - 0.9).abs() < 1e-4);

        // Inheritance opt-out under override: Song harmony (+2 deg) applies to raw Chord Cell (1),
        // unless Build II overrides it with Pad Chords (3, which contains active Follow with +0 deg at step 0).
        let mut p2 = Project::empty();
        p2.bars = cadence_music::tempo::BarCount::new(2).unwrap();
        p2.root_midi = 60;
        p2.scale = vec![0, 2, 4, 5, 7, 9, 11];
        p2.racks
            .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
        p2.nodes.push(Node::named(
            1,
            "Motif",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap())],
            },
        ));
        p2.nodes.push(Node::named(
            2,
            "SongHarm",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 2.0,
                }],
            },
        ));
        p2.nodes.push(Node::named(
            3,
            "FlatHarm",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        ));
        p2.nodes.push(Node::named(
            4,
            "FixedMotif",
            NodeBody::Apply {
                op: TransformOp::Follow,
                bypassed: false,
                main: 1,
                side: vec![3],
            },
        ));
        // Node 5 is an independent root motif that Build II overrides with FixedMotif (4).
        p2.nodes.push(Node::named(
            5,
            "LeadBase",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap())],
            },
        ));
        p2.harmony = Some(2);
        let mut lane = Lane::new(20, "Lead", 10);
        lane.placements.push(Placement::new(100, 5, 0, 32));
        p2.lanes.push(lane);
        p2.sections.push(Section::new(30, "Part", 16));
        p2.instances.push(SectionInstance::new(40, 30, 0));
        p2.instances.push(SectionInstance::new(41, 30, 16));
        let score2 = p2
            .apply(Edit::SetInstanceNodeOverride {
                instance: 41,
                target: 5,
                replacement: Some(4),
            })
            .unwrap();
        // Part I inherits SongHarm (+2 deg -> E4 = 64).
        assert_eq!(score2.step_events(0)[0].midi, 64);
        assert_eq!(p2.trace_step(20, 0, &[]).unwrap().harmony_offset, 2);
        // Part II overrides 5 -> FixedMotif (active Follow opts out of SongHarm -> C4 = 60).
        assert_eq!(score2.step_events(16)[0].midi, 60);
        let tr16 = p2.trace_step(20, 16, &[]).unwrap();
        assert_eq!(tr16.harmony_offset, 0);
        assert_eq!(tr16.sounding_notes[0].midi, 60);
    }

    #[test]
    fn trace_step_distinguishes_sounded_material_rest_explicit_silence_empty_and_exceptions() {
        let mut p = shared_chord_two_visit_project();

        // 1. Sounded step: Build I Arp Shimmer step 0 (Rhythm Gate = true).
        let sounded = p.trace_step(21, 0, &[]).unwrap();
        assert_eq!(sounded.resolution, StepResolution::Sounded);
        assert_eq!(sounded.sheet, Some(Sheet::Section));
        assert_eq!(sounded.placement, Some(101));
        assert_eq!(sounded.stages.len(), 4);
        assert_eq!(sounded.stages[0].node_name, "Chord Cell");
        assert_eq!(sounded.stages[1].node_name, "Pad Chords");
        assert_eq!(sounded.stages[2].node_name, "Sparkle Arp");
        assert_eq!(sounded.stages[3].node_name, "Arp Shimmer");
        assert_eq!(
            sounded.stages[3].side_inputs[0].value,
            NodeValue::Rhythm(true)
        );
        assert!(!sounded.sounding_notes.is_empty());

        // 2. MaterialRest step: Build I Arp Shimmer step 3 (Rhythm Gate = false masks out Sparkle Arp!).
        let rest = p.trace_step(21, 3, &[]).unwrap();
        assert_eq!(rest.resolution, StepResolution::MaterialRest);
        assert_eq!(rest.placement, Some(101));
        assert!(rest.sounding_notes.is_empty());
        let mask_stage = rest.stages.last().unwrap();
        assert_eq!(mask_stage.node_name, "Arp Shimmer");
        assert!(
            mask_stage
                .input
                .as_ref()
                .and_then(NodeValue::notes)
                .is_some_and(|evs| !evs.is_empty()),
            "Mask input must expose the arpeggiated notes that were masked out"
        );
        assert!(mask_stage.output.notes().is_some_and(|evs| evs.is_empty()));
        assert_eq!(mask_stage.side_inputs[0].role, "Mask");
        assert_eq!(mask_stage.side_inputs[0].value, NodeValue::Rhythm(false));

        // 3. ExplicitSilence step: Build II Arp Shimmer step 48 (Silence 102 occludes placement 101).
        let silenced = p.trace_step(21, 48, &[]).unwrap();
        assert_eq!(
            silenced.resolution,
            StepResolution::ExplicitSilence {
                silence_id: 102,
                occluded_placement: Some(101),
            }
        );
        assert_eq!(silenced.sheet, Some(Sheet::Instance));
        assert_eq!(silenced.root_node, Some(6));
        assert!(silenced.stages.last().unwrap().output.active());
        assert!(silenced.output_events.is_empty());
        assert!(silenced.sounding_notes.is_empty());

        // 4. Empty step: Build I Arp Shimmer step 28 (placement 101 ends at step 24).
        let empty = p.trace_step(21, 28, &[]).unwrap();
        assert_eq!(empty.resolution, StepResolution::Empty);
        assert_eq!(empty.sheet, None);
        assert!(empty.stages.is_empty());
        assert!(empty.sounding_notes.is_empty());

        // 5. Placement-local exceptions: explicit rest at step 1, override note at step 3.
        p.apply_transaction(&[
            Edit::SetException {
                placement: 101,
                step: 1,
                events: Some(Vec::new()),
            },
            Edit::SetException {
                placement: 101,
                step: 3,
                events: Some(vec![
                    NoteEvent::midi(3, 76).with_velocity(Velocity::new(0.9).unwrap())
                ]),
            },
        ])
        .unwrap();
        let rest_exc = p.trace_step(21, 1, &[]).unwrap();
        assert_eq!(rest_exc.resolution, StepResolution::MaterialRest);
        assert!(rest_exc.local_exception);
        assert!(rest_exc.sounding_notes.is_empty());
        assert_eq!(rest_exc.stages.len(), 4); // underlying chain still traced

        let note_exc = p.trace_step(21, 3, &[]).unwrap();
        assert_eq!(note_exc.resolution, StepResolution::Sounded);
        assert!(note_exc.local_exception);
        assert_eq!(note_exc.sounding_notes.len(), 1);
        assert_eq!(note_exc.sounding_notes[0].midi, 76);
        assert!(note_exc.sounding_notes[0].local_exception);
    }

    #[test]
    fn trace_node_chain_maps_clocks_through_temporal_variation_bypass_and_control_stages() {
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(2).unwrap();
        p.root_midi = 60;
        p.scale = vec![0, 2, 4, 5, 7, 9, 11];
        p.racks
            .push(Rack::voice(10, "Lead", RackPatch::default_synth()));

        // Base 4-step notes: degrees [1, 2, 3, 4] on steps 0..4.
        p.nodes.push(Node::named(
            1,
            "ScaleRun",
            NodeBody::Notes {
                length_steps: 4,
                events: (0..4u32)
                    .map(|s| {
                        NoteEvent::degree(s, (s + 1) as i16)
                            .with_velocity(Velocity::new(0.8).unwrap())
                    })
                    .collect(),
            },
        ));
        // Variation overriding step 1 to degree 7.
        p.nodes.push(Node::named(
            2,
            "VarRun",
            NodeBody::Variation {
                base: 1,
                changes: vec![StepChange::events(
                    1,
                    vec![NoteEvent::degree(1, 7).with_velocity(Velocity::new(0.9).unwrap())],
                )],
            },
        ));
        // Reverse (period 4): output step 2 reads input step 1.
        p.nodes.push(Node::named(
            3,
            "RevRun",
            NodeBody::Apply {
                op: TransformOp::Reverse,
                bypassed: false,
                main: 2,
                side: Vec::new(),
            },
        ));
        // Shift +1: output step 3 reads RevRun at step 2 -> VarRun at step 1 (degree 7!).
        p.nodes.push(Node::named(
            4,
            "ShiftRun",
            NodeBody::Apply {
                op: TransformOp::Shift { steps: 1 },
                bypassed: false,
                main: 3,
                side: Vec::new(),
            },
        ));
        // Bypassed Transpose +12.
        p.nodes.push(Node::named(
            5,
            "BypTrans",
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: 12 },
                bypassed: true,
                main: 4,
                side: Vec::new(),
            },
        ));
        // Control curve (0.65) attached to "cutoff".
        p.nodes.push(Node::named(
            6,
            "CutCurve",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 4,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.65,
                }],
            },
        ));
        p.nodes.push(Node::named(
            7,
            "Controlled",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 5,
                side: vec![6],
            },
        ));
        // Concat [Controlled (4), ScaleRun (4)] -> period 8.
        p.nodes.push(Node::named(
            8,
            "ConcatNode",
            NodeBody::Apply {
                op: TransformOp::Concat,
                bypassed: false,
                main: 7,
                side: vec![1],
            },
        ));

        let mut lane = Lane::new(20, "Lead", 10);
        lane.placements.push(Placement::new(100, 8, 0, 16));
        p.lanes.push(lane);
        p.validate().unwrap();

        // Step 3 -> Concat chooses Controlled (7) at rem=3 -> BypTrans (3) -> Shift (3) -> Rev (2) -> Var (1) -> Base (1).
        let trace = p.trace_step(20, 3, &[]).unwrap();
        assert_eq!(trace.resolution, StepResolution::Sounded);
        let stage_times: Vec<(&str, i64)> = trace
            .stages
            .iter()
            .map(|s| (s.node_name.as_str(), s.stage_time))
            .collect();
        assert_eq!(
            stage_times,
            vec![
                ("ScaleRun", 1),
                ("VarRun", 1),
                ("RevRun", 2),
                ("ShiftRun", 3),
                ("BypTrans", 3),
                ("Controlled", 3),
                ("ConcatNode", 3),
            ]
        );
        // VarRun shows diff: input degree 2 (D4) -> output degree 7 (B4 = 71).
        assert_eq!(
            trace.stages[1].input.as_ref().unwrap().notes().unwrap()[0].pitch,
            Pitch::degree(2)
        );
        assert_eq!(
            trace.stages[1].output.notes().unwrap()[0].pitch,
            Pitch::degree(7)
        );
        // BypTrans is marked bypassed and passes output unchanged.
        assert!(trace.stages[4].bypassed);
        assert_eq!(trace.stages[4].input, Some(trace.stages[4].output.clone()));
        // Controlled attaches cutoff=0.65 in both side_inputs and output_events.
        assert_eq!(trace.stages[5].side_inputs[0].role, "Control");
        assert_eq!(trace.stages[5].side_inputs[0].value, NodeValue::Value(0.65));
        assert_eq!(
            trace.output_events[0].controls,
            vec![("cutoff".to_string(), 0.65)]
        );
        assert_eq!(trace.sounding_notes[0].midi, 71); // B4

        // Step 5 -> Concat chooses side[0] = ScaleRun (1) at rem=1 -> degree 2 (D4 = 62).
        let trace5 = p.trace_step(20, 5, &[]).unwrap();
        assert_eq!(trace5.stages.len(), 2);
        assert_eq!(trace5.stages[0].node_name, "ScaleRun");
        assert_eq!(trace5.stages[0].stage_time, 1);
        assert_eq!(trace5.stages[1].node_name, "ConcatNode");
        assert_eq!(trace5.sounding_notes[0].midi, 62);
    }

    #[test]
    fn every_and_concat_branches_do_not_falsely_warn_duplicate_control_target() {
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
        p.racks
            .push(Rack::voice(10, "Synth", RackPatch::default_synth()));
        p.nodes.push(Node::named(
            1,
            "Base",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        p.nodes.push(Node::named(
            2,
            "CurveA",
            NodeBody::Values {
                period: 4,
                unit: ValueUnit::Normalized,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.25,
                }],
            },
        ));
        p.nodes.push(Node::named(
            3,
            "CurveB",
            NodeBody::Values {
                period: 4,
                unit: ValueUnit::Normalized,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.85,
                }],
            },
        ));
        p.nodes.push(Node::named(
            4,
            "CtrlA",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        ));
        p.nodes.push(Node::named(
            5,
            "CtrlB",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 1,
                side: vec![3],
            },
        ));
        // Mutually exclusive Every(2, CtrlA, CtrlB) targeting the same param on distinct cycles.
        p.nodes.push(Node::named(
            6,
            "AltEvery",
            NodeBody::Apply {
                op: TransformOp::Every { interval: 2 },
                bypassed: false,
                main: 4,
                side: vec![5],
            },
        ));
        let mut lane = Lane::new(20, "Lead", 10);
        lane.placements.push(Placement::new(100, 6, 0, 16));
        p.lanes.push(lane);
        p.validate().unwrap();

        let warnings = p.check_control_warnings();
        assert!(
            !warnings.iter().any(|w| matches!(
                w.kind,
                cadence_model::material::ControlWarningKind::DuplicateTarget { .. }
            )),
            "mutually exclusive Every branches must not emit DuplicateTarget: {warnings:?}"
        );

        // Wrapping AltEvery with an OUTER Control("cutoff") DOES genuinely collide with CtrlA/CtrlB.
        p.nodes.push(Node::named(
            7,
            "OuterCtrl",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 6,
                side: vec![2],
            },
        ));
        p.lanes[0].placements[0].node = 7;
        p.validate().unwrap();
        let nested_warnings = p.check_control_warnings();
        assert!(
            nested_warnings.iter().any(|w| matches!(
                w.kind,
                cadence_model::material::ControlWarningKind::DuplicateTarget { .. }
            )),
            "outer Control wrapping branch Control on same target must emit DuplicateTarget"
        );
    }

    #[test]
    fn inspect_event_and_trace_agree_under_section_key_harmony_carryover_and_multi_clock_parents() {
        use cadence_playback::arrangement_view::{arrangement_notes, inspect_event, ArrangementRequest};

        // 1. Section key + conductor harmony parity between inspect_event and trace_step.
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
        p.root_midi = 60; // C4
        p.scale = vec![0, 2, 4, 5, 7, 9, 11];
        p.racks
            .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
        p.nodes.push(Node::named(
            1,
            "Base",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    NoteEvent::degree(0, 1),
                    NoteEvent::degree(1, 3).with_offset(0.75).unwrap(),
                ],
            },
        ));
        // Stack reading shared parent `Base` at two distinct clocks (0 and Shift(+1)) + Swing carry-over!
        p.nodes.push(Node::named(
            2,
            "Shifted",
            NodeBody::Apply {
                op: TransformOp::Shift { steps: 1 },
                bypassed: false,
                main: 1,
                side: Vec::new(),
            },
        ));
        p.nodes.push(Node::named(
            3,
            "Stacked",
            NodeBody::Apply {
                op: TransformOp::Stack,
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        ));
        p.nodes.push(Node::named(
            4,
            "Swung",
            NodeBody::Apply {
                op: TransformOp::Swing { amount: 0.40 },
                bypassed: false,
                main: 3,
                side: Vec::new(),
            },
        ));
        p.nodes.push(Node::named(
            5,
            "SecHarm",
            NodeBody::Values {
                period: 4,
                unit: ValueUnit::Degrees,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 2.0,
                }],
            },
        ));
        let mut lane = Lane::new(20, "Lead", 10);
        lane.placements.push(Placement::new(100, 4, 0, 16));
        p.lanes.push(lane);

        let mut sec = Section::new(30, "Verse", 16);
        sec.conductor.key =
            Some(cadence_model::material::Key::new(65, vec![0, 2, 4, 5, 7, 9, 11]).unwrap());
        sec.conductor.harmony = Some(5); // +2 degrees
        p.sections.push(sec);
        p.instances.push(SectionInstance::new(40, 30, 0));
        p.validate().unwrap();

        let flags = LiveFlags::default();
        let compiled = p.compile_with_flags(&flags).unwrap();
        let proj = arrangement_notes(
            &p,
            &compiled,
            &flags,
            ArrangementRequest {
                start_step: 0,
                step_count: 16,
                lane: Some(20),
            },
        )
        .unwrap();

        // Find the Swing carry-over note landing on step 2 (from odd step 1 offset 0.75 + 0.40 = 1.15).
        let carry_note = proj
            .notes
            .iter()
            .find(|n| n.key.song_step == 2)
            .expect("carry-over note on step 2");
        let insp = inspect_event(&p, &compiled, &flags, carry_note.key).unwrap();
        let step_trace = p.trace_step(20, 2, &[]).unwrap();

        // Both inspect_event and trace_step see section key F4 + harmony +2 -> root 65, harmony 2.
        assert_eq!(step_trace.key_root_midi, 65);
        assert_eq!(step_trace.harmony_offset, 2);
        // Swing carry-over traces `Stacked` (3) at step 1 (time 1) in addition to time 2.
        assert!(
            insp.sources
                .iter()
                .any(|s| s.node == 3 && s.time == 1 && s.role == "Swing carry-over"),
            "inspect_event must trace Swing carry-over from time 1: {:?}",
            insp.sources
        );
        // Multi-clock shared parent `Base` (1) is traced as a full non-reference entry at BOTH time 1 and time 0!
        let base_non_ref_times: Vec<i64> = insp
            .sources
            .iter()
            .filter(|s| s.node == 1 && !s.reference_only)
            .map(|s| s.time)
            .collect();
        assert!(
            base_non_ref_times.contains(&1) && base_non_ref_times.contains(&0),
            "shared parent read at multiple clocks must not collapse distinct times into reference_only: {:?}",
            insp.sources
        );
        // Verified key + harmony applied to evaluated value inside inspect_event (not song C4 / 0 harmony):
        let root_src = insp
            .sources
            .iter()
            .find(|s| s.node == 4 && s.time == 2)
            .expect("root Swung source");
        assert_eq!(
            Some(&root_src.value),
            step_trace.stages.last().map(|s| &s.output),
            "inspect_event must evaluate under the same section key & harmony as trace_step"
        );
    }
}
