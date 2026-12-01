//! Deterministic `Score` roadmap walker (`walk_score`) and musical duration parser
//! (`parse_duration_in`) shared by `ScoreRibbonView`, `c` Section Cue Radial, Vamp, and `--key-script`.

use anyhow::{bail, ensure, Context, Result};
use cadence_core::graph::{
    InPort, NodeId, OutPort, Project, ResolvedSection, ScoreEdge, ScoreTransition, WirePayload,
    MAX_BARS,
};
use cadence_core::music::TimeSignature;
use std::collections::BTreeMap;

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
    pub steps: u64,
    pub pickup_steps: i8,
    pub has_loop_back: bool,
    pub volta_pass: Option<u8>,
    pub resolved: ResolvedSection,
}

/// Deterministic unrolled timeline walked from [`Project::start_section`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScoreTimeline {
    pub spans: Vec<ScoreSectionSpan>,
    pub total_bars: u32,
    pub total_steps: u64,
}

impl ScoreTimeline {
    /// Locate the active [`ScoreSectionSpan`] containing `step` (wrapping on non-empty timelines).
    pub fn span_at_step(&self, step: u64) -> Option<&ScoreSectionSpan> {
        if self.spans.is_empty() {
            return None;
        }
        let pos = if self.total_steps > 0 {
            step % self.total_steps
        } else {
            0
        };
        self.spans
            .iter()
            .rfind(|sp| pos >= sp.start_step && pos < sp.start_step.saturating_add(sp.steps))
            .or_else(|| self.spans.last())
    }

    /// Locate the first span for `section_id` (optionally matching `pass`).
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

/// Walk `Score` transition wires from `project.start_section`, honoring `VoltaPass`,
/// `LoopBack { repeats }`, and `pickup_steps` anacrusis overlaps up to `MAX_BARS`.
pub fn walk_score(project: &Project) -> ScoreTimeline {
    let mut raw_spans: Vec<(NodeId, u8, i8, bool, Option<u8>, ResolvedSection)> = Vec::new();
    let mut pass_counts: BTreeMap<NodeId, u8> = BTreeMap::new();
    let mut loop_counts: BTreeMap<NodeId, u8> = BTreeMap::new();
    let mut accumulated_bars: u32 = 0;
    let mut cursor = Some((project.start_section, 0_i8, None));

    while let Some((sid, pickup_in, volta_in)) = cursor {
        let Ok(resolved) = project.resolve_section(sid) else {
            break;
        };
        if accumulated_bars.saturating_add(u32::from(resolved.bars)) > u32::from(MAX_BARS) {
            break;
        }
        let pass = pass_counts
            .entry(sid)
            .and_modify(|p| *p = p.saturating_add(1))
            .or_insert(1);
        let cur_pass = *pass;

        let outgoing: Vec<(NodeId, ScoreEdge)> = project
            .graph
            .wires()
            .values()
            .filter_map(|w| {
                if !w.muted && w.from == (sid, OutPort::Out) && w.to.1 == InPort::ScoreIn {
                    if let WirePayload::Score(edge) = w.payload {
                        return Some((w.to.0, edge));
                    }
                }
                None
            })
            .collect();

        // Priority: (1) matching VoltaPass(cur_pass), (2) unexhausted LoopBack, (3) Next.
        let mut chosen: Option<(NodeId, ScoreEdge, bool, Option<u8>)> = None;
        for &(dst, edge) in &outgoing {
            if let ScoreTransition::VoltaPass { pass: vp } = edge.transition {
                if vp == cur_pass {
                    chosen = Some((dst, edge, false, Some(vp)));
                    break;
                }
            }
        }
        if chosen.is_none() {
            for &(dst, edge) in &outgoing {
                if let ScoreTransition::LoopBack { repeats } = edge.transition {
                    let used = loop_counts.get(&sid).copied().unwrap_or(0);
                    if used < repeats {
                        loop_counts.insert(sid, used + 1);
                        chosen = Some((dst, edge, true, None));
                        break;
                    }
                }
            }
        }
        if chosen.is_none() {
            for &(dst, edge) in &outgoing {
                if edge.transition == ScoreTransition::Next {
                    // Prevent unbounded trivial self/mutual Next loops when no LoopBack was used.
                    let dst_passes = pass_counts.get(&dst).copied().unwrap_or(0);
                    if dst_passes == 0 || loop_counts.values().any(|&c| c > 0 && dst_passes <= c) {
                        chosen = Some((dst, edge, false, None));
                        break;
                    }
                }
            }
        }

        let has_loop = outgoing
            .iter()
            .any(|(_, e)| matches!(e.transition, ScoreTransition::LoopBack { .. }));
        accumulated_bars = accumulated_bars.saturating_add(u32::from(resolved.bars));
        raw_spans.push((sid, cur_pass, pickup_in, has_loop, volta_in, resolved));

        cursor = chosen.map(|(dst, edge, _, vp)| (dst, edge.pickup_steps, vp));
    }

    let mut spans = Vec::with_capacity(raw_spans.len());
    let mut cur_bar = 0_u32;
    let mut cur_step = 0_u64;
    for (index, (sid, pass, pickup_steps, has_loop_back, volta_pass, resolved)) in
        raw_spans.into_iter().enumerate()
    {
        let total_passes = pass_counts.get(&sid).copied().unwrap_or(1);
        let name = project
            .graph
            .node(sid)
            .map_or_else(|| format!("Section {sid}"), |n| n.name.clone());
        let spb = resolved.time_signature.steps_per_bar() as u64;
        let section_steps = (u64::from(resolved.bars) * spb).max(1);
        let start_step = if pickup_steps < 0 {
            cur_step.saturating_sub(pickup_steps.unsigned_abs() as u64)
        } else {
            cur_step.saturating_add(pickup_steps as u64)
        };
        spans.push(ScoreSectionSpan {
            index,
            section_id: sid,
            name,
            pass,
            total_passes,
            start_bar: cur_bar,
            bars: resolved.bars,
            start_step,
            steps: section_steps,
            pickup_steps,
            has_loop_back,
            volta_pass,
            resolved,
        });
        cur_bar = cur_bar.saturating_add(u32::from(spans.last().expect("pushed").bars));
        cur_step = cur_step.saturating_add(section_steps);
    }

    ScoreTimeline {
        spans,
        total_bars: cur_bar,
        total_steps: cur_step,
    }
}

/// Parse a musical duration string (`"2 bars"`, `"4 beats"`, `"16 steps"`) into 16th-note steps
/// in the given [`TimeSignature`].
pub fn parse_duration_in(text: &str, time_signature: TimeSignature) -> Result<u64> {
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
