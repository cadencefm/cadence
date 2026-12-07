//! Deterministic nonlinear `Score` graph walk (`walk_score`) resolving `Section` `Δ` inheritance
//! via [`crate::graph::Project::resolve_section_for_pass`], `VoltaPass` endings, `LoopBack` repeats,
//! `DalSegno` / `DaCapo` / `ToCoda` / `Fine` roadmaps, `pickup_steps` anacrusis overlaps, `EndRule`,
//! `MAX_BARS`, meter-derived `960 PPQ` tick spans, active rig/part summaries, and the mixed-meter
//! [`BarMap`].

use super::bar_map::BarMap;
use super::control::{resolve_target_norm, ControlEvalCtx};
use crate::graph::{
    ChordVoicing, InPort, NodeBody, NodeId, OutPort, ParamId, ParamTarget, PitchSpec, Project,
    ProjectGraph, ResolvedSection, ScaleSpec, ScoreEdge, ScoreTransition, SectionSpec, WireId,
    WirePayload, MAX_BARS, SECTION_CAPO_MAX, SECTION_CAPO_MIN,
};
use crate::music::{EndRule, TimeSignature};
use crate::score::TEMPO_BPM;
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Hard safety ceiling on unrolled spans emitted by [`walk_score`] to guarantee cycle-safe termination.
pub const MAX_SCORE_SPANS: usize = 512;
/// Maximum graph hop depth when tracing downstream instrument targets for arrangement summaries.
const MAX_TARGET_TRACE_DEPTH: usize = 8;
/// Minimum conductor swing ratio (`0.0` = straight).
const SECTION_SWING_MIN: f32 = 0.0;
/// Maximum conductor swing ratio (`0.5` = hard triplet/delayed offbeat).
const SECTION_SWING_MAX: f32 = 0.5;

/// Coarse musical role of an active part in a [`SectionSpan`] for arrangement summaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartRole {
    Rhythm,
    Harmony,
    Lead,
    Bass,
    Transform,
    Modulation,
}

/// Active rig/part summary entry attached to each unrolled [`SectionSpan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionPartSummary {
    /// Root active generator, transform, or modulator node ID.
    pub node_id: NodeId,
    /// Display name of the active node.
    pub name: String,
    /// Coarse musical role for arrangement lane grouping.
    pub role: PartRole,
    /// Downstream rig/group or instrument target names driven by this part.
    pub targets: Vec<String>,
    /// Resolved section-local step phase offset (from `ActivationSpec.phase_offset_steps`).
    pub phase_offset_steps: i16,
    /// Resolved section-local semitone transpose (from `ActivationSpec.transpose_semitones`).
    pub transpose_semitones: i8,
}

/// One unrolled section occurrence along the [`ScoreTimeline`].
#[derive(Clone, Debug, PartialEq)]
pub struct SectionSpan {
    /// Section node ID.
    pub section_id: NodeId,
    /// Human-readable section name.
    pub section_name: String,
    /// 1-based pass number for this section (`1`, `2`, ...).
    pub pass_index: u16,
    /// Total number of passes of `section_id` across the entire unrolled timeline.
    pub pass_total: u16,
    /// Inclusive zero-based starting bar index.
    pub start_bar: usize,
    /// Exclusive zero-based ending bar index (`start_bar + bars`).
    pub end_bar: usize,
    /// Inclusive starting 16th-note song step (downbeat of `start_bar`).
    pub start_step: u64,
    /// Exclusive ending 16th-note song step (downbeat of `end_bar`).
    pub end_step: u64,
    /// Inclusive starting `960 PPQ` tick (derived dynamically from each bar's [`TimeSignature`]).
    pub start_tick: u64,
    /// Exclusive ending `960 PPQ` tick (`start_tick + bars * time_signature.ticks_per_bar()`).
    pub end_tick: u64,
    /// Signed anacrusis pickup offset in 16th-note steps from the incoming [`ScoreEdge`].
    pub pickup_steps: i8,
    /// Effective step at which this section's generators become active (shifted earlier when
    /// `pickup_steps > 0` for anacrusis overlap, or later when `pickup_steps < 0`).
    pub active_start_step: u64,
    /// Effective section tempo in BPM.
    pub bpm: f64,
    /// Effective section time signature.
    pub time_signature: TimeSignature,
    /// Effective section musical key & scale.
    pub scale: ScaleSpec,
    /// Effective section conductor swing (`0.0..=0.5`).
    pub swing: f32,
    /// Effective section capo offset in semitones (`-12..=+12`, applied to scale-degree pitches).
    pub capo: i8,
    /// True if this section carries the Segno (`𝄋`) target marker.
    pub is_segno: bool,
    /// True if this section carries the Coda (`𝄌`) target marker.
    pub is_coda: bool,
    /// True if this section terminates the score on a D.S./D.C. return pass (`Fine`).
    pub is_fine: bool,
    /// Active root generator/modulator nodes (`Empty` when the section node itself is muted).
    pub active_nodes: BTreeSet<NodeId>,
    /// Optional section-local `[start_step, end_step)` sub-windows restricting activated nodes.
    pub active_windows: BTreeMap<NodeId, (u16, u16)>,
    /// Optional harmonic progression `Control` node feeding `Section.HarmonyIn`.
    pub harmony_source: Option<NodeId>,
    /// Resolved section-scoped parameter `Pin`s (`base_section` `Δ` inheritance applied).
    pub pins: BTreeMap<ParamTarget, f32>,
    /// Resolved section-scoped per-node mute overrides (`base_section` `Δ` inheritance applied).
    pub mute_overrides: BTreeMap<NodeId, bool>,
    /// Resolved section-scoped per-node phase offsets in steps.
    pub phase_offsets: BTreeMap<NodeId, i16>,
    /// Resolved section-scoped per-node semitone transpositions.
    pub transposes: BTreeMap<NodeId, i8>,
    /// Deterministic active rig/part summary for arrangement views.
    pub active_parts: Vec<SectionPartSummary>,
    /// Incoming `Score` wire that transitioned into this span (`None` on initial entry).
    pub incoming_wire: Option<WireId>,
    /// Incoming transition rule (`None` on initial entry).
    pub transition_in: Option<ScoreTransition>,
    /// Outgoing `Score` wire taken to exit this span (`None` when the walk terminates here).
    pub exit_wire_id: Option<WireId>,
}

impl SectionSpan {
    /// Number of bars in this section span (`end_bar - start_bar`).
    #[inline]
    pub const fn bars(&self) -> usize {
        self.end_bar.saturating_sub(self.start_bar)
    }

    /// Structural length of this section span in 16th-note steps (`end_step - start_step`).
    #[inline]
    pub const fn length_steps(&self) -> u64 {
        self.end_step.saturating_sub(self.start_step)
    }

    /// Structural length of this section span in exact rational `960 PPQ` ticks (`end_tick - start_tick`).
    #[inline]
    pub const fn length_ticks(&self) -> u64 {
        self.end_tick.saturating_sub(self.start_tick)
    }

    /// True if `song_step` lies inside this span's active generator window `[active_start_step, end_step)`.
    #[inline]
    pub const fn is_active_at(&self, song_step: u64) -> bool {
        song_step >= self.active_start_step && song_step < self.end_step
    }
}

/// Complete unrolled score roadmap, mixed-meter [`BarMap`], and per-step tempo table.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreTimeline {
    pub spans: Vec<SectionSpan>,
    pub bar_map: BarMap,
    pub total_bars: usize,
    pub total_steps: u64,
    pub total_ticks: u64,
    pub step_bpm: Vec<f64>,
    pub end_rule: EndRule,
}

impl ScoreTimeline {
    /// Primary section span whose structural `[start_step, end_step)` contains `song_step`.
    pub fn span_at_step(&self, song_step: u64) -> Option<&SectionSpan> {
        if song_step >= self.total_steps || self.spans.is_empty() {
            return None;
        }
        let idx = self
            .spans
            .partition_point(|s| s.start_step <= song_step)
            .saturating_sub(1);
        self.spans
            .get(idx)
            .filter(|s| song_step >= s.start_step && song_step < s.end_step)
    }

    /// Iterate over all section spans active at `song_step` (supporting anacrusis `pickup_steps`
    /// overlaps where the upcoming section's generators anticipate the bar boundary).
    pub fn active_spans_at_step(&self, song_step: u64) -> impl Iterator<Item = &SectionSpan> {
        self.spans.iter().filter(move |s| s.is_active_at(song_step))
    }

    /// Total rendered audio frames across the unrolled score at `sample_rate` Hz.
    #[inline]
    pub fn total_frames(&self, sample_rate: u32) -> u64 {
        self.bar_map.total_frames(sample_rate)
    }
}

/// Walk `Score` edges starting at `project.start_section` and produce a deterministic [`ScoreTimeline`].
pub fn walk_score(project: &Project) -> Result<ScoreTimeline> {
    walk_score_with_live(project, None)
}

/// Walk `Score` edges with optional live parameter overrides (`live_values`).
pub fn walk_score_with_live(
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
) -> Result<ScoreTimeline> {
    project.meta.validate()?;
    let start_node = project
        .graph
        .node(project.start_section)
        .with_context(|| format!("start_section {} does not exist", project.start_section))?;
    ensure!(
        matches!(start_node.body, NodeBody::Section(_)),
        "start_section {} must be a Section node",
        project.start_section
    );

    let segno_target = project
        .graph
        .nodes()
        .iter()
        .find_map(|(&nid, n)| match &n.body {
            NodeBody::Section(sec) if sec.is_segno => Some(nid),
            _ => None,
        });
    let coda_target = project
        .graph
        .nodes()
        .iter()
        .find_map(|(&nid, n)| match &n.body {
            NodeBody::Section(sec) if sec.is_coda => Some(nid),
            _ => None,
        });

    let mut spans: Vec<SectionSpan> = Vec::new();
    let mut bar_specs: Vec<(TimeSignature, f64)> = Vec::new();
    let mut visit_counts: BTreeMap<NodeId, u16> = BTreeMap::new();
    let mut loop_taken: BTreeMap<WireId, u8> = BTreeMap::new();
    let mut jump_taken: BTreeSet<WireId> = BTreeSet::new();
    let mut in_return_pass = false;

    let mut current_id = project.start_section;
    let mut incoming_wire: Option<WireId> = None;
    let mut incoming_edge: Option<ScoreEdge> = None;
    let mut bar_cursor = 0usize;
    let mut step_cursor = 0u64;
    let mut tick_cursor = 0u64;

    loop {
        ensure!(
            spans.len() < MAX_SCORE_SPANS,
            "Score walk exceeded MAX_SCORE_SPANS ({MAX_SCORE_SPANS}); check for unbounded score cycles"
        );
        let sec_node = project
            .graph
            .node(current_id)
            .with_context(|| format!("Section {current_id} missing during score walk"))?;
        ensure!(
            matches!(sec_node.body, NodeBody::Section(_)),
            "Score wire targeted non-Section node {current_id}"
        );

        let pass = {
            let entry = visit_counts.entry(current_id).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };

        let resolved: ResolvedSection =
            project.resolve_section_for_pass(current_id, u8::try_from(pass).ok())?;
        let bars = usize::from(resolved.bars.max(1));
        let next_bar_cursor = bar_cursor + bars;
        ensure!(
            next_bar_cursor <= usize::from(MAX_BARS),
            "Score walk exceeded MAX_BARS ({MAX_BARS}) at section '{}' ({current_id}); \
             check for unbounded Next cycles or excessive LoopBack repeats",
            sec_node.name
        );

        let eff_bpm = resolve_section_conductor_f64(
            project,
            current_id,
            SectionSpec::PARAM_BPM,
            resolved.bpm,
            step_cursor as f64,
            resolved.bpm,
            &resolved.pins,
            live_values,
        )
        .clamp(*TEMPO_BPM.start(), *TEMPO_BPM.end());
        let eff_swing = resolve_section_conductor_f32(
            project,
            current_id,
            SectionSpec::PARAM_SWING,
            resolved.swing,
            step_cursor as f64,
            eff_bpm,
            &resolved.pins,
            live_values,
        )
        .clamp(SECTION_SWING_MIN, SECTION_SWING_MAX);
        let eff_capo = resolve_section_conductor_f32(
            project,
            current_id,
            SectionSpec::PARAM_CAPO,
            f32::from(resolved.capo),
            step_cursor as f64,
            eff_bpm,
            &resolved.pins,
            live_values,
        )
        .round()
        .clamp(f32::from(SECTION_CAPO_MIN), f32::from(SECTION_CAPO_MAX))
            as i8;

        let spb = resolved.time_signature.steps_per_bar().max(1) as u64;
        let span_steps = (bars as u64) * spb;
        let start_step = step_cursor;
        let end_step = start_step + span_steps;

        let tpb = u64::from(resolved.time_signature.ticks_per_bar());
        let span_ticks = (bars as u64).saturating_mul(tpb);
        let start_tick = tick_cursor;
        let end_tick = start_tick.saturating_add(span_ticks);

        let pickup_steps = incoming_edge.map_or(0, |e| e.pickup_steps);
        let active_start_step = if pickup_steps >= 0 {
            start_step.saturating_sub(pickup_steps as u64)
        } else {
            let delay = (-i16::from(pickup_steps)) as u64;
            (start_step + delay).min(end_step)
        };

        for _ in 0..bars {
            bar_specs.push((resolved.time_signature, eff_bpm));
        }

        let active_nodes = resolved.effective_active_nodes(&project.graph);
        let active_parts = summarize_active_parts(
            &project.graph,
            &active_nodes,
            &resolved.phase_offsets,
            &resolved.transposes,
        );

        let is_segno = resolved.is_segno;
        let is_coda = resolved.is_coda;
        let is_fine = resolved.is_fine;

        spans.push(SectionSpan {
            section_id: current_id,
            section_name: sec_node.name.clone(),
            pass_index: pass,
            pass_total: 0,
            start_bar: bar_cursor,
            end_bar: next_bar_cursor,
            start_step,
            end_step,
            start_tick,
            end_tick,
            pickup_steps,
            active_start_step,
            bpm: eff_bpm,
            time_signature: resolved.time_signature,
            scale: resolved.scale,
            swing: eff_swing,
            capo: eff_capo,
            is_segno,
            is_coda,
            is_fine,
            active_nodes,
            active_windows: resolved.active_windows,
            harmony_source: resolved.harmony_source,
            pins: resolved.pins,
            mute_overrides: resolved.mute_overrides,
            phase_offsets: resolved.phase_offsets,
            transposes: resolved.transposes,
            active_parts,
            incoming_wire,
            transition_in: incoming_edge.map(|e| e.transition),
            exit_wire_id: None,
        });

        bar_cursor = next_bar_cursor;
        step_cursor = end_step;
        tick_cursor = end_tick;

        // Traditional Fine termination: stops playback on a D.S./D.C. return pass.
        if in_return_pass && is_fine {
            break;
        }

        if let Some((wid, target_sec, edge)) = select_outgoing_score_edge(
            project,
            current_id,
            pass,
            &mut in_return_pass,
            segno_target,
            coda_target,
            &mut loop_taken,
            &mut jump_taken,
        )? {
            if let Some(last) = spans.last_mut() {
                last.exit_wire_id = Some(wid);
            }
            current_id = target_sec;
            incoming_wire = Some(wid);
            incoming_edge = Some(edge);
        } else {
            break;
        }
    }

    for span in &mut spans {
        span.pass_total = visit_counts
            .get(&span.section_id)
            .copied()
            .unwrap_or(1)
            .max(1);
    }

    let bar_map = BarMap::from_bar_specs(bar_specs, project.meta.time_signature, project.meta.bpm);
    let total_steps = bar_map.total_steps();
    let mut step_bpm = Vec::with_capacity(total_steps as usize);
    for span in &spans {
        let len = span.length_steps() as usize;
        step_bpm.resize(step_bpm.len() + len, span.bpm);
    }

    Ok(ScoreTimeline {
        spans,
        bar_map,
        total_bars: bar_cursor,
        total_steps,
        total_ticks: tick_cursor,
        step_bpm,
        end_rule: project.meta.end_rule,
    })
}

#[allow(clippy::too_many_arguments)]
fn select_outgoing_score_edge(
    project: &Project,
    section_id: NodeId,
    pass: u16,
    in_return_pass: &mut bool,
    segno_target: Option<NodeId>,
    coda_target: Option<NodeId>,
    loop_taken: &mut BTreeMap<WireId, u8>,
    jump_taken: &mut BTreeSet<WireId>,
) -> Result<Option<(WireId, NodeId, ScoreEdge)>> {
    let mut fine_edge = false;
    let mut to_coda_match: Option<(WireId, NodeId, ScoreEdge)> = None;
    let mut volta_exact: Option<(WireId, NodeId, ScoreEdge)> = None;
    let mut volta_highest_prior: Option<(u8, WireId, NodeId, ScoreEdge)> = None;
    let mut loop_match: Option<(WireId, NodeId, ScoreEdge, u8)> = None;
    let mut ds_match: Option<(WireId, NodeId, ScoreEdge)> = None;
    let mut dc_match: Option<(WireId, NodeId, ScoreEdge)> = None;
    let mut next_match: Option<(WireId, NodeId, ScoreEdge)> = None;

    for (&wid, wire) in project.graph.wires() {
        if wire.muted || wire.from != (section_id, OutPort::Out) || wire.to.1 != InPort::ScoreIn {
            continue;
        }
        let WirePayload::Score(edge) = wire.payload else {
            continue;
        };
        edge.validate()?;
        let dst = wire.to.0;
        match edge.transition {
            ScoreTransition::Fine => {
                fine_edge = true;
            }
            ScoreTransition::ToCoda => {
                if to_coda_match.is_none() {
                    let resolved_dst = if dst != section_id {
                        Some(dst)
                    } else {
                        coda_target.filter(|&c| c != section_id)
                    };
                    if let Some(target) = resolved_dst {
                        to_coda_match = Some((wid, target, edge));
                    }
                }
            }
            ScoreTransition::VoltaPass { pass: p } => {
                let pu = u16::from(p);
                if pu == pass && volta_exact.is_none() {
                    volta_exact = Some((wid, dst, edge));
                } else if pu < pass
                    && volta_highest_prior.is_none_or(|(best_p, _, _, _)| p > best_p)
                {
                    volta_highest_prior = Some((p, wid, dst, edge));
                }
            }
            ScoreTransition::LoopBack { repeats } => {
                let used = loop_taken.get(&wid).copied().unwrap_or(0);
                if used < repeats && loop_match.is_none() {
                    loop_match = Some((wid, dst, edge, used));
                }
            }
            ScoreTransition::DalSegno => {
                if !jump_taken.contains(&wid) && ds_match.is_none() {
                    let target = if dst != section_id {
                        dst
                    } else {
                        segno_target.unwrap_or(project.start_section)
                    };
                    ds_match = Some((wid, target, edge));
                }
            }
            ScoreTransition::DaCapo => {
                if !jump_taken.contains(&wid) && dc_match.is_none() {
                    let target = if dst != section_id {
                        dst
                    } else {
                        project.start_section
                    };
                    dc_match = Some((wid, target, edge));
                }
            }
            ScoreTransition::Next => {
                if next_match.is_none() {
                    next_match = Some((wid, dst, edge));
                }
            }
        }
    }

    // On a D.S./D.C. return pass, `Fine` terminates and `ToCoda` branches straight to the Coda.
    if *in_return_pass {
        if fine_edge {
            return Ok(None);
        }
        if let Some(chosen) = to_coda_match {
            return Ok(Some(chosen));
        }
    }

    if let Some(chosen) = volta_exact {
        return Ok(Some(chosen));
    }

    if let Some((wid, dst, edge, used)) = loop_match {
        loop_taken.insert(wid, used + 1);
        return Ok(Some((wid, dst, edge)));
    }

    // Outside a D.S./D.C. pass, `ToCoda` can also exit after a section has been visited before.
    if !*in_return_pass && pass >= 2 {
        if let Some(chosen) = to_coda_match {
            return Ok(Some(chosen));
        }
    }

    if let Some((wid, target, edge)) = ds_match {
        jump_taken.insert(wid);
        *in_return_pass = true;
        return Ok(Some((wid, target, edge)));
    }

    if let Some((wid, target, edge)) = dc_match {
        jump_taken.insert(wid);
        *in_return_pass = true;
        return Ok(Some((wid, target, edge)));
    }

    if let Some(chosen) = next_match {
        return Ok(Some(chosen));
    }

    // On a D.S./D.C. return pass through a volta-branched section (e.g., Verse pass 3 when
    // only Volta 1 & Volta 2 exist), follow the highest prior volta exit cleanly.
    if *in_return_pass {
        if let Some((_, wid, dst, edge)) = volta_highest_prior {
            return Ok(Some((wid, dst, edge)));
        }
    }

    Ok(None)
}

fn summarize_active_parts(
    graph: &ProjectGraph,
    active_nodes: &BTreeSet<NodeId>,
    phase_offsets: &BTreeMap<NodeId, i16>,
    transposes: &BTreeMap<NodeId, i8>,
) -> Vec<SectionPartSummary> {
    let mut parts = Vec::with_capacity(active_nodes.len());
    for &nid in active_nodes {
        let Some(node) = graph.node(nid) else {
            continue;
        };
        if node.muted {
            continue;
        }
        let (targets, reaches_split) = trace_downstream_targets(graph, nid);
        let role = classify_part_role(&node.name, &node.body, &targets, reaches_split);
        parts.push(SectionPartSummary {
            node_id: nid,
            name: node.name.clone(),
            role,
            targets,
            phase_offset_steps: phase_offsets.get(&nid).copied().unwrap_or(0),
            transpose_semitones: transposes.get(&nid).copied().unwrap_or(0),
        });
    }
    parts
}

fn trace_downstream_targets(graph: &ProjectGraph, root: NodeId) -> (Vec<String>, bool) {
    let mut visited = BTreeSet::from([root]);
    let mut queue = VecDeque::from([(root, 0usize)]);
    let mut targets = BTreeSet::new();
    let mut reaches_split = false;

    while let Some((cur, depth)) = queue.pop_front() {
        if depth >= MAX_TARGET_TRACE_DEPTH {
            continue;
        }
        for w in graph.wires().values() {
            if w.muted || w.from.0 != cur {
                continue;
            }
            let dst = w.to.0;
            let Some(dst_node) = graph.node(dst) else {
                continue;
            };
            match &dst_node.body {
                NodeBody::Transform(_) | NodeBody::Variation(_) => {
                    if visited.insert(dst) {
                        queue.push_back((dst, depth + 1));
                    }
                }
                NodeBody::Split(_) => {
                    reaches_split = true;
                    if let Some(gid) = dst_node.group {
                        if let Some(grp) = graph.group(gid) {
                            targets.insert(grp.name.clone());
                            continue;
                        }
                    }
                    targets.insert(dst_node.name.clone());
                }
                NodeBody::Section(_) => {}
                _ => {
                    if let Some(gid) = dst_node.group {
                        if let Some(grp) = graph.group(gid) {
                            targets.insert(grp.name.clone());
                            continue;
                        }
                    }
                    targets.insert(dst_node.name.clone());
                }
            }
        }
    }

    (targets.into_iter().collect(), reaches_split)
}

fn classify_part_role(
    name: &str,
    body: &NodeBody,
    targets: &[String],
    reaches_split: bool,
) -> PartRole {
    match body {
        NodeBody::Curve(_) | NodeBody::Lfo(_) | NodeBody::Macro(_) => PartRole::Modulation,
        NodeBody::Transform(_) | NodeBody::Variation(_) => PartRole::Transform,
        NodeBody::Euclidean(_) => PartRole::Rhythm,
        NodeBody::Notes(spec) => {
            if reaches_split {
                return PartRole::Rhythm;
            }
            let lower_name = name.to_ascii_lowercase();
            let targets_bass = targets.iter().any(|t| {
                let lt = t.to_ascii_lowercase();
                lt.contains("bass") || lt.contains("sub")
            });
            if lower_name.contains("drum")
                || lower_name.contains("kit")
                || lower_name.contains("hat")
                || lower_name.contains("perc")
                || lower_name.contains("pocket")
            {
                return PartRole::Rhythm;
            }
            if lower_name.contains("bass") || lower_name.contains("sub") || targets_bass {
                return PartRole::Bass;
            }
            let has_chords = spec.events.iter().any(|ev| {
                ev.notes.len() > 1
                    || ev.notes.iter().any(|p| {
                        matches!(
                            p,
                            PitchSpec::Degree { chord, .. } if *chord != ChordVoicing::Single
                        )
                    })
            });
            if has_chords || lower_name.contains("chord") || lower_name.contains("harm") {
                return PartRole::Harmony;
            }
            let all_triggers = !spec.events.is_empty()
                && spec
                    .events
                    .iter()
                    .all(|ev| ev.notes.iter().all(|p| matches!(p, PitchSpec::Trigger)));
            if all_triggers {
                PartRole::Rhythm
            } else {
                PartRole::Lead
            }
        }
        _ => PartRole::Lead,
    }
}

fn has_conductor_override(
    project: &Project,
    target: ParamTarget,
    pins: &BTreeMap<ParamTarget, f32>,
    live: Option<&BTreeMap<ParamTarget, f32>>,
) -> bool {
    if pins.contains_key(&target) || live.is_some_and(|m| m.contains_key(&target)) {
        return true;
    }
    let ParamTarget::Node { node, param } = target else {
        return false;
    };
    project
        .graph
        .wires()
        .values()
        .any(|w| !w.muted && w.to == (node, InPort::Param(param)))
}

#[allow(clippy::too_many_arguments)]
fn resolve_section_conductor_f64(
    project: &Project,
    section_id: NodeId,
    param: ParamId,
    fallback: f64,
    song_step: f64,
    bpm: f64,
    pins: &BTreeMap<ParamTarget, f32>,
    live: Option<&BTreeMap<ParamTarget, f32>>,
) -> f64 {
    let target = ParamTarget::node(section_id, param);
    if !has_conductor_override(project, target, pins, live) {
        return fallback;
    }
    let Some(spec) = project
        .graph
        .node(section_id)
        .and_then(|n| n.body.param_spec(param))
    else {
        return fallback;
    };
    let ctx = ControlEvalCtx::at_song_step(song_step, bpm)
        .with_section(0.0, Some(pins))
        .with_live(live);
    resolve_target_norm(&project.graph, target, &ctx)
        .map_or(fallback, |norm| f64::from(spec.denormalize(norm)))
}

#[allow(clippy::too_many_arguments)]
fn resolve_section_conductor_f32(
    project: &Project,
    section_id: NodeId,
    param: ParamId,
    fallback: f32,
    song_step: f64,
    bpm: f64,
    pins: &BTreeMap<ParamTarget, f32>,
    live: Option<&BTreeMap<ParamTarget, f32>>,
) -> f32 {
    let target = ParamTarget::node(section_id, param);
    if !has_conductor_override(project, target, pins, live) {
        return fallback;
    }
    let Some(spec) = project
        .graph
        .node(section_id)
        .and_then(|n| n.body.param_spec(param))
    else {
        return fallback;
    };
    let ctx = ControlEvalCtx::at_song_step(song_step, bpm)
        .with_section(0.0, Some(pins))
        .with_live(live);
    resolve_target_norm(&project.graph, target, &ctx)
        .map_or(fallback, |norm| spec.denormalize(norm))
}
