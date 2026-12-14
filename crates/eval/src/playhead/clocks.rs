//! One traversal for point markers and intervals in a placement's source editors.
use super::consuming_nodes;
use cadence_model::material::{Id, NodeBody, NodeOverrideScope, NodeType, Placement, Played, Project, TransformOp,
    MAX_DEPTH, MAX_LITERAL_STEPS, MAX_NODES};
use cadence_model::params::NodeParam;
use cadence_model::params::ParamRef;
use cadence_sound::mixer::ValueMode;
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use crate::evaluator::Evaluator;

const CLOCK_EPSILON: f64 = 1e-9;

/// A local clock and its slope up to the next discontinuity in song time.
/// Reverse on a stepped input reverses cells and preserves their fractions.
#[derive(Clone, Copy)]
struct Clock {
    time: f64,
    rate: f64,
}

impl Clock {
    fn at(time: f64) -> Self {
        Self { time, rate: 1.0 }
    }
}

/// Only clock-changing edges distinguish two readings of the same node.
/// Visiting a shared subgraph through several transparent branches costs one traversal.
#[derive(Default)]
struct Walk {
    path: Vec<Hop>,
    seen: HashSet<(Id, Vec<Hop>)>,
    next: f64,
    variable: bool,
}

impl Walk {
    fn new() -> Self {
        Self {
            next: 1.0,
            ..Self::default()
        }
    }

    fn begin(&mut self) {
        self.path.clear();
        self.seen.clear();
        self.next = 1.0;
        self.variable = false;
    }

    /// An inactive input can become active before the next song step.
    fn through_cell(&mut self, clock: Clock) {
        self.variable = true;
        self.next = self
            .next
            .min((clock.time.floor() + 1.0 - clock.time) / clock.rate);
    }
}

/// Concat can read the same node twice. The entry time identifies which input
/// occurrence is active even when both ports point to an identical definition.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Hop {
    node: Id,
    concat_entry: i64,
}

pub(super) struct ClockMap<'a> {
    project: &'a Project,
    target: Id,
    roots: HashSet<Id>,
    live: &'a [(ParamRef, f32)],
}

impl<'a> ClockMap<'a> {
    pub(super) fn new(project: &'a Project, target: Id, live: &'a [(ParamRef, f32)]) -> Self {
        Self {
            project,
            target,
            roots: consuming_nodes(project, target),
            live,
        }
    }

    pub(super) fn reads(&self, root: Id) -> bool {
        self.roots.contains(&root)
    }

    /// Identical clocks in a diamond have one marker per use.
    pub(super) fn positions(
        &self,
        from: Id,
        time: f64,
        step: Option<u64>,
        scope: Option<NodeOverrideScope>,
        out: &mut Vec<f64>,
    ) -> Result<()> {
        out.clear();
        let mut walk = Walk::new();
        self.visit(
            from,
            Clock::at(time),
            step,
            scope,
            0,
            &mut walk,
            &mut |_, c| {
                if !out.iter().any(|t| (*t - c.time).abs() < CLOCK_EPSILON) {
                    out.push(c.time);
                }
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(
        &self,
        from: Id,
        clock: Clock,
        step: Option<u64>,
        scope: Option<NodeOverrideScope>,
        depth: usize,
        walk: &mut Walk,
        emit: &mut impl FnMut(&[Hop], Clock),
    ) -> Result<()> {
        let project = self.project;
        let (from, _) = project.resolve_node_override(scope, from);
        ensure!(depth < MAX_DEPTH, "Playback projection exceeds node depth");
        if !self.reads(from) || !walk.seen.insert((from, walk.path.clone())) {
            return Ok(());
        }
        ensure!(
            walk.seen.len() <= MAX_NODES,
            "Too many distinct material clocks"
        );
        if from == self.target {
            emit(&walk.path, clock);
            return Ok(());
        }
        let body = &project.node(from).context("Node missing")?.body;
        let mut descend = |child, next, walk: &mut Walk| {
            self.visit(child, next, step, scope, depth + 1, walk, emit)
        };
        let mut hop = Hop {
            node: from,
            concat_entry: 0,
        };
        let path_len = walk.path.len();
        match body {
            NodeBody::Apply {
                op,
                bypassed: true,
                main,
                ..
            } if op.can_bypass() => descend(*main, clock, walk)?,
            NodeBody::Apply { op, main, side, .. } => match op {
                TransformOp::Shift { steps } => {
                    walk.variable = true;
                    walk.path.push(hop);
                    let shift = Evaluator::new(&project).effective_node_param_at(
                            step,
                            self.live,
                            from,
                            NodeParam::ShiftSteps,
                            *steps as f32,
                            0,
                        )
                        .round();
                    descend(
                        *main,
                        Clock {
                            time: clock.time - f64::from(shift),
                            rate: clock.rate,
                        },
                        walk,
                    )?;
                }
                TransformOp::Reverse => {
                    walk.through_cell(clock);
                    walk.path.push(hop);
                    let period = project.node_period_in(*main, scope)?;
                    let ramp = matches!(project.node_type_in(*main, scope)?, NodeType::Values(_))
                        && project.value_mode_in(*main, scope)? == ValueMode::Ramp;
                    let time = crate::evaluator::reverse_time_f64(clock.time, period, ramp);
                    descend(*main, Clock { time, ..clock }, walk)?;
                }
                TransformOp::TimeScale { num, den } => {
                    walk.path.push(hop);
                    let scale = |t| crate::evaluator::timescale_time_f64(t, *num, *den);
                    // A rational subdivision can round just below its own cell
                    // boundary when converted back into a song position.
                    let time = scale(clock.time);
                    let nearest = time.round();
                    let time = if (time - nearest).abs() < CLOCK_EPSILON {
                        nearest
                    } else {
                        time
                    };
                    descend(
                        *main,
                        Clock {
                            time,
                            rate: scale(clock.rate),
                        },
                        walk,
                    )?;
                }
                TransformOp::Every { interval } => {
                    walk.through_cell(clock);
                    walk.path.push(hop);
                    let alternate = *side.first().context("Every requires an alternative")?;
                    let chosen = Evaluator::new(&project).resolve_every_target_in(
                        scope,
                        *interval,
                        *main,
                        alternate,
                        clock.time.floor() as i64,
                    )?;
                    descend(chosen, clock, walk)?;
                }
                TransformOp::Concat => {
                    let (child, time) =
                        Evaluator::new(&project).resolve_concat_time_in(scope, *main, side, clock.time)?;
                    walk.through_cell(clock);
                    hop.concat_entry = (clock.time - time).round() as i64;
                    walk.path.push(hop);
                    descend(child, Clock { time, ..clock }, walk)?;
                }
                TransformOp::Follow
                | TransformOp::Mask
                | TransformOp::Transpose { .. }
                | TransformOp::Velocity { .. }
                | TransformOp::Shape
                | TransformOp::Control { .. }
                | TransformOp::NotesFromValues { .. }
                | TransformOp::Swing { .. }
                | TransformOp::Ratchet { .. }
                | TransformOp::Chance { .. }
                | TransformOp::Arp { .. }
                | TransformOp::RangeFold { .. }
                | TransformOp::Stack => {
                    for child in body.source_ids().filter(|id| self.reads(*id)) {
                        descend(child, clock, walk)?;
                    }
                }
            },
            NodeBody::Variation { base, .. } => descend(*base, clock, walk)?,
            NodeBody::Notes { .. }
            | NodeBody::Rhythm { .. }
            | NodeBody::Values { .. }
            | NodeBody::SeededValues { .. }
            | NodeBody::Euclidean { .. } => {}
        }
        walk.path.truncate(path_len);
        Ok(())
    }

    fn include_step(
        &self,
        played: &Played<'_>,
        placement: &Placement,
        step: u32,
        period: f64,
        readers: &mut BTreeMap<Vec<Hop>, Reader>,
        walk: &mut Walk,
    ) -> Result<bool> {
        let start = placement.pattern_time(i64::from(step)) as f64;
        let step_u64 = u64::from(step);
        let owner = self
            .project
            .conductor_owner(step_u64, placement.context, played.instance);
        let scope = self.project.override_scope_for(owner);
        let mut offset = 0.0;
        let mut found = false;
        // Faster clocks may traverse several reversed cells in one song step.
        for _ in 0..MAX_LITERAL_STEPS {
            walk.begin();
            self.visit(
                placement.node,
                Clock::at(start + offset),
                Some(step_u64),
                scope,
                0,
                walk,
                &mut |path, clock| {
                    if let Some(reader) = readers.get_mut(path) {
                        reader.current = Some(clock);
                    }
                },
            )?;
            let next = (offset + walk.next).min(1.0);
            for reader in readers.values_mut() {
                if let Some(clock) = reader.current.take() {
                    found |= reader.append(f64::from(step) + offset, next - offset, clock, period);
                }
            }
            if next >= 1.0 - CLOCK_EPSILON {
                return Ok(found);
            }
            ensure!(next > offset, "Source clock cannot advance");
            offset = next;
        }
        anyhow::bail!("Source clock exceeds the editor's per-step resolution")
    }
}

/// A continuous portion of a reader, with source coordinates relative to one pass.
#[derive(Clone, Copy, PartialEq)]
struct Span {
    from: f64,
    until: f64,
    source: f64,
    rate: f64,
}

impl Span {
    fn position(self, time: f64) -> f64 {
        self.source + (time - self.from) * self.rate
    }
}

struct Reader {
    base: f64,
    current: Option<Clock>,
    spans: Vec<Span>,
}

impl Reader {
    fn append(&mut self, song: f64, length: f64, clock: Clock, period: f64) -> bool {
        let local = clock.time - self.base;
        let start = (-local / clock.rate).max(0.0);
        let end = ((period - local) / clock.rate).min(length);
        if start >= end {
            return false;
        }
        self.spans.push(Span {
            from: song + start,
            until: song + end,
            source: local.max(0.0),
            rate: clock.rate,
        });
        true
    }

    /// Gates may cross song steps, but never bridge a jump in source time.
    fn continuous_spans(mut self) -> Vec<Span> {
        self.spans
            .sort_unstable_by(|a, b| a.from.total_cmp(&b.from));
        self.spans.dedup_by(|next, prev| {
            if (prev.until - next.from).abs() < CLOCK_EPSILON
                && prev.rate == next.rate
                && (prev.position(next.from) - next.source).abs() < CLOCK_EPSILON
            {
                prev.until = next.until;
                true
            } else {
                false
            }
        });
        self.spans
    }
}

/// Source passes active at one occurrence in one resolved placement. Each path
/// through a merge has its own cycle, including when a pickup precedes step zero.
pub struct SourcePass {
    readers: Vec<Vec<Span>>,
}

impl SourcePass {
    pub fn at(
        project: &Project,
        played: &Played<'_>,
        node: Id,
        anchor: u32,
        live: &[(ParamRef, f32)],
    ) -> Result<Self> {
        ensure!(
            played.covers(u64::from(anchor)),
            "Occurrence outside the placement"
        );
        let placement = played.as_play().context("Silence has no material clock")?;
        ensure!(
            project.node_type(node)? == NodeType::Notes,
            "A note pass requires pitched material"
        );
        let period = project.editor_period(node)? as f64;
        let clocks = ClockMap::new(project, node, live);
        let mut readers = BTreeMap::new();
        let mut walk = Walk::new();
        let anchor_u64 = u64::from(anchor);
        let anchor_owner = project.conductor_owner(anchor_u64, placement.context, played.instance);
        let anchor_scope = project.override_scope_for(anchor_owner);
        clocks.visit(
            placement.node,
            Clock::at(placement.pattern_time(i64::from(anchor)) as f64),
            Some(anchor_u64),
            anchor_scope,
            0,
            &mut walk,
            &mut |path, clock| {
                let base = (clock.time / period).floor() * period;
                readers.insert(
                    path.to_vec(),
                    Reader {
                        base,
                        current: Some(clock),
                        spans: Vec::new(),
                    },
                );
            },
        )?;
        // A constant rate maps the entire placement with one interval. Overrides
        // can change the active graph at a section boundary inside a Song placement.
        if !walk.variable
            && project
                .instances
                .iter()
                .all(|i| i.node_overrides.is_empty())
            && project.sections.iter().all(|s| s.node_overrides.is_empty())
        {
            for reader in readers.values_mut() {
                if let Some(mut clock) = reader.current.take() {
                    clock.time -= f64::from(anchor - played.from) * clock.rate;
                    reader.append(
                        f64::from(played.from),
                        f64::from(played.until - played.from),
                        clock,
                        period,
                    );
                }
            }
        } else {
            for reader in readers.values_mut() {
                reader.current = None;
            }
            let mut include = |step| {
                clocks.include_step(played, placement, step, period, &mut readers, &mut walk)
            };
            for step in anchor..played.until {
                if !include(step)? {
                    break;
                }
            }
            for step in (played.from..anchor).rev() {
                if !include(step)? {
                    break;
                }
            }
        }
        let mut unique = Vec::new();
        for reader in readers.into_values() {
            let spans = reader.continuous_spans();
            if !spans.is_empty() && !unique.contains(&spans) {
                unique.push(spans);
            }
        }
        Ok(Self { readers: unique })
    }

    /// Only visit song steps capable of contributing an onset to this page.
    pub fn song_steps(&self, page: Range<usize>) -> Vec<Range<u64>> {
        let mut ranges: Vec<_> = self
            .readers
            .iter()
            .flatten()
            .filter_map(|span| {
                let project = |t: usize| {
                    (span.from + (t as f64 - span.source) / span.rate).clamp(span.from, span.until)
                };
                let start = project(page.start);
                let end = project(page.end);
                (start < end).then(|| start.floor() as u64..end.ceil() as u64)
            })
            .collect();
        ranges.sort_unstable_by_key(|r| r.start);
        ranges.dedup_by(|next, prev| {
            if next.start <= prev.end {
                prev.end = next.end.max(prev.end);
                true
            } else {
                false
            }
        });
        ranges
    }

    /// Map one sibling onset and gate into each distinct clock of the selected pass.
    pub fn project(&self, step: u64, offset: f32, gate: f32, mut emit: impl FnMut(f64, f32)) {
        let time = step as f64 + f64::from(offset);
        for reader in &self.readers {
            let index = reader.partition_point(|s| s.until <= time);
            if let Some(span) = reader.get(index).filter(|s| time >= s.from) {
                let duration = f64::from(gate).min(span.until - time) * span.rate;
                emit(span.position(time), duration as f32);
            }
        }
    }
}
