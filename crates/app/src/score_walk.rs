//! Score timeline projection, musical duration parsing (`parse_duration_in`),
//! live `ControlEvalCtx` parameter resolution, and audition target helpers
//! delegating directly to `cadence_core::eval`.

use anyhow::{bail, ensure, Context, Result};
use cadence_core::eval::{
    resolve_target_norm, walk_score_with_live as core_walk_score_with_live, BarMap, ControlEvalCtx,
    SectionSpan,
};
use cadence_core::graph::{
    ClusterEndpoint, GroupScope, InPort, NodeBody, NodeId, OutPort, ParamTarget, Project,
    ProjectGraph, ResolvedSection, ScoreEdge, ScoreTransition, SectionDelta, WirePayload,
};
use cadence_core::music::{EndRule, TimeSignature};
use std::collections::{BTreeMap, BTreeSet};

/// One unrolled section pass on the deterministic [`ScoreTimeline`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreSectionSpan {
    pub index: usize,
    pub section_id: NodeId,
    pub name: String,
    pub pass: u8,
    pub total_passes: u8,
    pub start_bar: u32,
    pub bars: u16,
    pub start_step: u64,
    pub active_start_step: u64,
    pub steps: u64,
    pub pickup_steps: i8,
    pub has_loop_back: bool,
    pub volta_pass: Option<u8>,
    pub resolved: ResolvedSection,
}

impl ScoreSectionSpan {
    #[inline]
    pub const fn end_step(&self) -> u64 {
        self.start_step.saturating_add(self.steps)
    }

    #[inline]
    pub const fn is_active_at(&self, song_step: u64) -> bool {
        song_step >= self.active_start_step && song_step < self.end_step()
    }
}

/// Deterministic unrolled timeline projected from [`cadence_core::eval::walk_score_with_live`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreTimeline {
    pub spans: Vec<ScoreSectionSpan>,
    pub bar_map: BarMap,
    pub total_bars: u32,
    pub total_steps: u64,
    pub end_rule: EndRule,
}

impl Default for ScoreTimeline {
    fn default() -> Self {
        Self {
            spans: Vec::new(),
            bar_map: BarMap::uniform(0, TimeSignature::default(), 120.0),
            total_bars: 0,
            total_steps: 0,
            end_rule: EndRule::default(),
        }
    }
}

impl ScoreTimeline {
    /// Locate the structural [`ScoreSectionSpan`] containing `step` (wrapping on non-empty timelines).
    pub fn span_at_step(&self, step: u64) -> Option<&ScoreSectionSpan> {
        if self.spans.is_empty() {
            return None;
        }
        let pos = if self.total_steps > 0 {
            step % self.total_steps
        } else {
            0
        };
        let idx = self
            .spans
            .partition_point(|sp| sp.start_step <= pos)
            .saturating_sub(1);
        self.spans
            .get(idx)
            .filter(|sp| pos >= sp.start_step && pos < sp.end_step())
            .or_else(|| self.spans.last())
    }

    /// Iterate over all section spans whose generator window `[active_start_step, end_step)` covers `step`.
    pub fn active_spans_at_step(&self, step: u64) -> impl Iterator<Item = &ScoreSectionSpan> {
        let pos = if self.total_steps > 0 {
            step % self.total_steps
        } else {
            0
        };
        self.spans.iter().filter(move |sp| sp.is_active_at(pos))
    }

    /// Locate the first span for `section_id` (optionally matching 1-based `pass`).
    pub fn find_section_span(
        &self,
        section_id: NodeId,
        pass: Option<u8>,
    ) -> Option<&ScoreSectionSpan> {
        self.spans
            .iter()
            .find(|sp| sp.section_id == section_id && pass.is_none_or(|wanted| sp.pass == wanted))
    }
}

/// Walk `Score` transition wires from `project.start_section` via [`cadence_core::eval::walk_score`].
pub fn walk_score(project: &Project) -> ScoreTimeline {
    walk_score_with_live(project, None)
}

/// Walk `Score` transition wires with optional live parameter overrides via
/// [`cadence_core::eval::walk_score_with_live`].
pub fn walk_score_with_live(
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
) -> ScoreTimeline {
    let Ok(core_tl) = core_walk_score_with_live(project, live_values) else {
        return ScoreTimeline::default();
    };
    let loop_back_sections: BTreeSet<NodeId> = project
        .graph
        .wires()
        .values()
        .filter_map(|w| {
            if !w.muted
                && w.from.1 == OutPort::Out
                && w.to.1 == InPort::ScoreIn
                && matches!(
                    w.payload,
                    WirePayload::Score(ScoreEdge {
                        transition: ScoreTransition::LoopBack { .. },
                        ..
                    })
                )
            {
                Some(w.from.0)
            } else {
                None
            }
        })
        .collect();

    let spans = core_tl
        .spans
        .into_iter()
        .enumerate()
        .map(|(index, sp)| project_span(index, sp, &loop_back_sections))
        .collect();

    ScoreTimeline {
        spans,
        bar_map: core_tl.bar_map,
        total_bars: core_tl.total_bars.min(u32::MAX as usize) as u32,
        total_steps: core_tl.total_steps,
        end_rule: core_tl.end_rule,
    }
}

fn project_span(
    index: usize,
    sp: SectionSpan,
    loop_back_sections: &BTreeSet<NodeId>,
) -> ScoreSectionSpan {
    let bars = sp.bars().min(usize::from(u16::MAX)) as u16;
    let steps = sp.length_steps();
    let volta_pass = match sp.transition_in {
        Some(ScoreTransition::VoltaPass { pass }) => Some(pass),
        _ => None,
    };
    let has_loop_back = loop_back_sections.contains(&sp.section_id)
        || matches!(sp.transition_in, Some(ScoreTransition::LoopBack { .. }));
    let resolved = ResolvedSection {
        section_id: sp.section_id,
        bars,
        bpm: sp.bpm,
        time_signature: sp.time_signature,
        scale: sp.scale,
        swing: sp.swing,
        active_nodes: sp.active_nodes,
        harmony_source: sp.harmony_source,
        pins: sp.pins,
        mute_overrides: sp.mute_overrides,
    };
    ScoreSectionSpan {
        index,
        section_id: sp.section_id,
        name: sp.section_name,
        pass: sp.pass_index.min(u16::from(u8::MAX)) as u8,
        total_passes: sp.pass_total.min(u16::from(u8::MAX)) as u8,
        start_bar: sp.start_bar.min(u32::MAX as usize) as u32,
        bars,
        start_step: sp.start_step,
        active_start_step: sp.active_start_step,
        steps,
        pickup_steps: sp.pickup_steps,
        has_loop_back,
        volta_pass,
        resolved,
    }
}

/// Collect all nodes explicitly bound to `Section` activation wires or `SectionDelta`s,
/// matching the exact gating set of `cadence_core::eval`.
pub fn collect_section_bound_nodes(graph: &ProjectGraph) -> BTreeSet<NodeId> {
    let mut bound = BTreeSet::new();
    for w in graph.wires().values() {
        if !w.muted && w.from.1 == OutPort::Activate && w.to.1 == InPort::ScoreActivate {
            bound.insert(w.to.0);
        }
    }
    for node in graph.nodes().values() {
        if let NodeBody::Section(sec) = &node.body {
            for delta in &sec.deltas {
                match *delta {
                    SectionDelta::Activate { node: id } | SectionDelta::Suppress { node: id } => {
                        bound.insert(id);
                    }
                    SectionDelta::Swap {
                        inherited,
                        replacement,
                    } => {
                        bound.insert(inherited);
                        bound.insert(replacement);
                    }
                    SectionDelta::Pin { .. } | SectionDelta::MuteOverride { .. } => {}
                }
            }
        }
    }
    bound
}

/// Resolve a live-modulated parameter target via `cadence_core::eval::resolve_target_norm`.
#[inline]
pub fn resolve_live_param_norm(
    graph: &ProjectGraph,
    target: ParamTarget,
    ctx: &ControlEvalCtx<'_>,
) -> Option<f32> {
    resolve_target_norm(graph, target, ctx)
}

/// Resolve the canonical audition [`NodeId`] for a [`ClusterEndpoint`], matching
/// [`cadence_core::eval::compile_group_audition_score`] when focused on a [`ClusterEndpoint::FoldedGroup`].
pub fn resolve_endpoint_audition_target(
    project: &Project,
    endpoint: ClusterEndpoint,
) -> Option<NodeId> {
    match endpoint {
        ClusterEndpoint::Node(nid) => project.graph.node(nid).map(|_| nid),
        ClusterEndpoint::FoldedGroup(gid) => {
            let grp = project.graph.group(gid)?;
            match &grp.scope {
                GroupScope::Visual => grp
                    .members
                    .iter()
                    .copied()
                    .find(|&nid| {
                        project
                            .graph
                            .node(nid)
                            .is_some_and(|n| matches!(n.body, NodeBody::Split(_)))
                    })
                    .or_else(|| grp.members.first().copied()),
                GroupScope::Poly { .. } => grp.members.first().copied(),
            }
        }
    }
}

fn parse_duration_parts(text: &str) -> Result<(u64, &str)> {
    let trimmed = text.trim();
    ensure!(!trimmed.is_empty(), "Duration cannot be empty");
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    let (count_str, unit) = match parts.as_slice() {
        [n] => (*n, "steps"),
        [n, u] => (*n, *u),
        _ => bail!("Expected '<count> [bars|beats|steps]', got '{trimmed}'"),
    };
    let count: u64 = count_str
        .parse()
        .with_context(|| format!("Invalid duration count '{count_str}'"))?;
    Ok((count, unit))
}

/// Parse a musical duration string (`"2 bars"`, `"4 beats"`, `"16 steps"`) into 16th-note steps
/// in the given [`TimeSignature`].
pub fn parse_duration_in(text: &str, time_signature: TimeSignature) -> Result<u64> {
    let (count, unit) = parse_duration_parts(text)?;
    let mult = match unit.to_ascii_lowercase().as_str() {
        "bar" | "bars" => time_signature.steps_per_bar() as u64,
        "beat" | "beats" => time_signature.steps_per_beat() as u64,
        "step" | "steps" => 1,
        other => bail!("Unknown duration unit '{other}' (expected bars, beats, or steps)"),
    };
    count
        .checked_mul(mult)
        .context("Duration step count overflowed u64")
}

/// Parse a musical duration string starting at `from_step` across a mixed-meter [`BarMap`].
pub fn parse_duration_on_bar_map(text: &str, bar_map: &BarMap, from_step: u64) -> Result<u64> {
    let (count, unit) = parse_duration_parts(text)?;
    match unit.to_ascii_lowercase().as_str() {
        "step" | "steps" => Ok(count),
        "beat" | "beats" => {
            let meter = bar_map.bar_at_step(from_step).meter;
            count
                .checked_mul(meter.steps_per_beat() as u64)
                .context("Duration step count overflowed u64")
        }
        "bar" | "bars" => {
            if count == 0 {
                return Ok(0);
            }
            let start_bar = bar_map.bar_at_step(from_step);
            let mut cursor = from_step;
            let rel = from_step.saturating_sub(start_bar.start_step);
            for i in 0..count {
                let bar_idx = start_bar
                    .bar
                    .checked_add(i as usize)
                    .context("Bar index overflowed usize")?;
                let span = bar_map.bar_span(bar_idx);
                cursor = cursor
                    .checked_add(u64::from(span.length_steps))
                    .context("Duration step count overflowed u64")?;
            }
            let _ = rel;
            Ok(cursor.saturating_sub(from_step))
        }
        other => bail!("Unknown duration unit '{other}' (expected bars, beats, or steps)"),
    }
}
