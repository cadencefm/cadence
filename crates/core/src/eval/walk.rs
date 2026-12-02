//! Deterministic `Score` graph walk (`walk_score`) resolving `Section` `Δ` inheritance,
//! `VoltaPass` endings, `LoopBack` repeats, `pickup_steps` anacrusis overlaps, `EndRule`,
//! `MAX_BARS`, and building the mixed-meter [`BarMap`].

use super::bar_map::BarMap;
use super::control::{resolve_target_norm, ControlEvalCtx};
use crate::graph::{
    InPort, NodeBody, NodeId, OutPort, ParamId, ParamTarget, Project, ResolvedSection, ScaleSpec,
    ScoreEdge, ScoreTransition, WireId, WirePayload, MAX_BARS,
};
use crate::music::{EndRule, TimeSignature};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

const SECTION_PARAM_BPM: ParamId = ParamId(1);
const SECTION_PARAM_SWING: ParamId = ParamId(2);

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
    /// Active root generator/modulator nodes (`Empty` when the section node itself is muted).
    pub active_nodes: BTreeSet<NodeId>,
    /// Optional harmonic progression `Control` node feeding `Section.HarmonyIn`.
    pub harmony_source: Option<NodeId>,
    /// Resolved section-scoped parameter `Pin`s (`base_section` `Δ` inheritance applied).
    pub pins: BTreeMap<ParamTarget, f32>,
    /// Resolved section-scoped per-node mute overrides (`base_section` `Δ` inheritance applied).
    pub mute_overrides: BTreeMap<NodeId, bool>,
    /// Incoming `Score` wire that transitioned into this span (`None` on initial entry).
    pub incoming_wire: Option<WireId>,
    /// Incoming transition rule (`None` on initial entry).
    pub transition_in: Option<ScoreTransition>,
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

    let mut spans: Vec<SectionSpan> = Vec::new();
    let mut bar_specs: Vec<(TimeSignature, f64)> = Vec::new();
    let mut visit_counts: BTreeMap<NodeId, u16> = BTreeMap::new();
    let mut loop_taken: BTreeMap<WireId, u8> = BTreeMap::new();

    let mut current_id = project.start_section;
    let mut incoming_wire: Option<WireId> = None;
    let mut incoming_edge: Option<ScoreEdge> = None;
    let mut bar_cursor = 0usize;
    let mut step_cursor = 0u64;

    loop {
        let sec_node = project
            .graph
            .node(current_id)
            .with_context(|| format!("Section {current_id} missing during score walk"))?;
        ensure!(
            matches!(sec_node.body, NodeBody::Section(_)),
            "Score wire targeted non-Section node {current_id}"
        );

        let resolved: ResolvedSection = project.resolve_section(current_id)?;
        let bars = usize::from(resolved.bars.max(1));
        let next_bar_cursor = bar_cursor + bars;
        ensure!(
            next_bar_cursor <= usize::from(MAX_BARS),
            "Score walk exceeded MAX_BARS ({MAX_BARS}) at section '{}' ({current_id}); \
             check for unbounded Next cycles or excessive LoopBack repeats",
            sec_node.name
        );

        let pass = {
            let entry = visit_counts.entry(current_id).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };

        let eff_bpm = resolve_section_conductor_f64(
            project,
            current_id,
            SECTION_PARAM_BPM,
            resolved.bpm,
            step_cursor as f64,
            resolved.bpm,
            &resolved.pins,
            live_values,
        )
        .clamp(20.0, 300.0);
        let eff_swing = resolve_section_conductor_f32(
            project,
            current_id,
            SECTION_PARAM_SWING,
            resolved.swing,
            step_cursor as f64,
            eff_bpm,
            &resolved.pins,
            live_values,
        )
        .clamp(0.0, 0.5);

        let spb = resolved.time_signature.steps_per_bar().max(1) as u64;
        let span_steps = (bars as u64) * spb;
        let start_step = step_cursor;
        let end_step = start_step + span_steps;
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

        let active_nodes = if resolved
            .mute_overrides
            .get(&current_id)
            .copied()
            .unwrap_or(sec_node.muted)
        {
            BTreeSet::new()
        } else {
            let mut active = resolved.active_nodes;
            for (&nid, &muted) in &resolved.mute_overrides {
                if muted {
                    active.remove(&nid);
                }
            }
            active
        };

        spans.push(SectionSpan {
            section_id: current_id,
            section_name: sec_node.name.clone(),
            pass_index: pass,
            pass_total: 0,
            start_bar: bar_cursor,
            end_bar: next_bar_cursor,
            start_step,
            end_step,
            pickup_steps,
            active_start_step,
            bpm: eff_bpm,
            time_signature: resolved.time_signature,
            scale: resolved.scale,
            swing: eff_swing,
            active_nodes,
            harmony_source: resolved.harmony_source,
            pins: resolved.pins,
            mute_overrides: resolved.mute_overrides,
            incoming_wire,
            transition_in: incoming_edge.map(|e| e.transition),
        });

        bar_cursor = next_bar_cursor;
        step_cursor = end_step;

        if let Some((wid, target_sec, edge)) =
            select_outgoing_score_edge(project, current_id, pass, &mut loop_taken)?
        {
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
        step_bpm,
        end_rule: project.meta.end_rule,
    })
}

fn select_outgoing_score_edge(
    project: &Project,
    section_id: NodeId,
    pass: u16,
    loop_taken: &mut BTreeMap<WireId, u8>,
) -> Result<Option<(WireId, NodeId, ScoreEdge)>> {
    let mut volta_match: Option<(WireId, NodeId, ScoreEdge)> = None;
    let mut loop_match: Option<(WireId, NodeId, ScoreEdge, u8)> = None;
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
            ScoreTransition::VoltaPass { pass: p } => {
                if u16::from(p) == pass && volta_match.is_none() {
                    volta_match = Some((wid, dst, edge));
                }
            }
            ScoreTransition::LoopBack { repeats } => {
                let used = loop_taken.get(&wid).copied().unwrap_or(0);
                if used < repeats && loop_match.is_none() {
                    loop_match = Some((wid, dst, edge, used));
                }
            }
            ScoreTransition::Next => {
                if next_match.is_none() {
                    next_match = Some((wid, dst, edge));
                }
            }
        }
    }

    if let Some(chosen) = volta_match {
        return Ok(Some(chosen));
    }
    if let Some((wid, dst, edge, used)) = loop_match {
        loop_taken.insert(wid, used + 1);
        return Ok(Some((wid, dst, edge)));
    }
    Ok(next_match)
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
