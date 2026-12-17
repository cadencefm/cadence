//! Select the source once per interval. Pins keep their native units until
//! the destination is known. Macros carry the selected curve through fan-out.
use super::{lookup_live_value, Id, Project, ValueClock};
use super::{Leaf, NodeBody};
use crate::material::compile::SoundSlotCtx;
use crate::material::MacroBinding;
use crate::mixer::OutParam;
use crate::params::{NodeParam, ParamRef};
use crate::score::{
    automation::{Block, Contour, Motion, Timeline},
    FrameStep, FrameValue,
};
use anyhow::{ensure, Result};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(in crate::material) enum Signal<'a> {
    Fixed(f32),
    Curve(Leaf<'a>, Option<MacroBinding>),
}
impl Signal<'_> {
    fn value(self) -> Result<f32> {
        match self {
            Self::Fixed(v) => Ok(v),
            Self::Curve(leaf, binding) => {
                let v = leaf.value()?.clamp(0., 1.);
                Ok(binding.map_or(v, |b| b.evaluate(v)))
            }
        }
    }
    fn bind(self, b: MacroBinding) -> Self {
        match self {
            Self::Fixed(v) => Self::Fixed(b.evaluate(v)),
            Self::Curve(leaf, _) => Self::Curve(leaf, Some(b)),
        }
    }
}

impl FrameValue<Signal<'_>> {
    pub(super) fn sample_value(self) -> Result<FrameValue> {
        Ok(match self {
            Self::Normalized(v) => FrameValue::Normalized(v.value()?),
            Self::Written => FrameValue::Written,
            Self::Native(n) => FrameValue::Native(n),
        })
    }
}

/// Each range has one revision, one set of overrides and a continuous
/// song clock. An automated Shift may choose a different clock on each step.
struct Range<'a> {
    song: &'a Project,
    step: Option<u64>,
    live: &'a [(ParamRef, f32)],
    start: usize,
    end: usize,
}

/// A score build borrows all revisions until the last lane is prepared.
/// Only the immutable contours themselves go into the score.
pub(in crate::material) struct Curves<'a> {
    ranges: Vec<Range<'a>>,
    sources: Sources<'a>,
    length: usize,
    moving: HashSet<ParamRef>,
}
/// Only a destination downstream of a driven Shift needs a fresh source
/// decision at every song step. Include alternative branches and scoped
/// replacements even when they are inactive at the start of the window.
fn moving_clocks(project: &Project, targets: &mut HashSet<ParamRef>) {
    let destinations = |m: &crate::material::Modulation| {
        let mac = match m.target {
            ParamRef::Macro { index } => project.macros.iter().find(|m| m.index == index),
            _ => None,
        };
        std::iter::once(m.target).chain(
            mac.into_iter()
                .flat_map(|m| m.bindings.iter().map(|b| b.target)),
        )
    };
    let mut pending: Vec<Id> = project
        .modulations
        .iter()
        .flat_map(destinations)
        .filter_map(|addr| match addr {
            ParamRef::Node {
                node,
                param: NodeParam::ShiftSteps,
            } => Some(node),
            _ => None,
        })
        .collect();
    if pending.is_empty() {
        return;
    }
    let mut parents: HashMap<Id, Vec<Id>> = HashMap::new();
    for node in &project.nodes {
        for child in node.body.source_ids() {
            parents.entry(child).or_default().push(node.id);
        }
    }
    for &(source, replacement) in project
        .sections
        .iter()
        .flat_map(|s| &s.node_overrides)
        .chain(project.instances.iter().flat_map(|s| &s.node_overrides))
    {
        parents.entry(replacement).or_default().push(source);
    }
    let mut moving = HashSet::new();
    while let Some(node) = pending.pop() {
        if moving.insert(node) {
            if let Some(upstream) = parents.get(&node) {
                pending.extend(upstream);
            }
        }
    }
    targets.extend(
        project
            .modulations
            .iter()
            .filter(|m| moving.contains(&m.node))
            .flat_map(destinations),
    );
}

impl<'a> Curves<'a> {
    pub(in crate::material) fn new(slots: &[SoundSlotCtx<'a>], projects: &[&Project]) -> Self {
        let mut moving = HashSet::new();
        for project in projects {
            moving_clocks(project, &mut moving);
        }
        let mut ranges = Vec::new();
        let mut start = 0;
        while let Some(&(song, step, live)) = slots.get(start) {
            let mut end = start + 1;
            let scope = step.and_then(|s| song.override_scope_at(s));
            while let Some(&(other, next, updates)) = slots.get(end) {
                if !std::ptr::eq(song, other)
                    || (live != updates)
                    || next != step.map(|s| s.saturating_add((end - start) as u64))
                    || next.and_then(|s| song.override_scope_at(s)) != scope
                {
                    break;
                }
                end += 1;
            }
            ranges.push(Range {
                song,
                step,
                live,
                start,
                end,
            });
            start = end;
        }
        Self {
            ranges,
            sources: Sources::default(),
            length: slots.len(),
            moving,
        }
    }

    pub(in crate::material) fn controls(
        &mut self,
        address: ParamRef,
        mut select: impl FnMut(Reading<'a>) -> Result<Signal<'a>>,
    ) -> Result<Timeline<Motion>> {
        self.compile(address, |reading, cache| cache.motion(select(reading)?))
    }

    pub(in crate::material) fn markers(
        &mut self,
        address: ParamRef,
    ) -> Result<Timeline<FrameStep>> {
        self.compile(address, |reading, cache| {
            Ok(match reading.marker(address)? {
                FrameValue::Normalized(signal) => {
                    let (motion, clock) = cache.motion(signal)?;
                    (FrameStep::Normalized(motion), clock)
                }
                FrameValue::Native(frame) => (FrameStep::Native(frame), None),
                FrameValue::Written => (FrameStep::Written, None),
            })
        })
    }

    fn compile<T: PartialEq>(
        &mut self,
        address: ParamRef,
        mut prepare: impl FnMut(Reading<'a>, &mut Sources<'a>) -> Result<(T, Option<ValueClock>)>,
    ) -> Result<Timeline<T>> {
        let mut timeline = Timeline::new(self.length);
        let moving = self.moving.contains(&address);
        let mut visits = 0;
        for range in &self.ranges {
            let Some(first) = range.step else {
                let pos = crate::score::automation::tail_position(range.song.arrangement_steps());
                let reading = range
                    .song
                    .reading(Some(pos.floor() as u64), range.live)
                    .at(pos, f64::INFINITY);
                let (value, _) = prepare(reading, &mut self.sources)?;
                timeline.push(Block::held(range.end, pos, value));
                continue;
            };
            let start = first as f64;
            let mut block = Block::new(range.end, start - range.start as f64);
            let mut at = start;
            let mut end = start + (range.end - range.start) as f64;
            let mut resume = Vec::new();
            while at < end {
                visits += 1;
                ensure!(
                    visits <= 2 * crate::material::MAX_SONG_STEPS,
                    "Automation exceeds the score's source-change capacity"
                );
                let step = range.step.map(|_| at.floor() as u64);
                let limit = if moving {
                    end.min(at.floor() + 1.)
                } else {
                    end
                };
                let reading = range.song.reading(step, range.live).at(at, limit);
                let (value, clock) = prepare(reading, &mut self.sources)?;
                if let Some((period, limit)) = clock.and_then(|c| c.repeat) {
                    ensure!(
                        resume.len() < crate::material::MAX_DEPTH,
                        "Nested automation cycle exceeds clock depth"
                    );
                    block.repeat(resume.len(), at, limit, period);
                    resume.push((limit, end));
                    end = period.turn(at);
                    continue;
                }
                let until = clock.map_or(limit, |c| c.until);
                ensure!(until > at, "Automation clock lost resolution");
                block.push(until, value);
                at = until;
                while at >= end {
                    let Some((next, outer)) = resume.pop() else {
                        break;
                    };
                    at = next;
                    end = outer;
                }
            }
            timeline.push(block);
        }
        Ok(timeline)
    }
}

#[derive(Default)]
struct Sources<'a> {
    entries: HashMap<*const NodeBody, (&'a NodeBody, Arc<Contour>)>,
}

impl<'a> Sources<'a> {
    fn motion(&mut self, signal: Signal<'a>) -> Result<(Motion, Option<ValueClock>)> {
        use std::collections::hash_map::Entry;
        let (leaf, binding) = match signal {
            Signal::Fixed(v) => return Ok((Motion::fixed(v), None)),
            Signal::Curve(leaf, binding) => (leaf, binding),
        };
        if let Some(b) = binding {
            b.validate()?;
        }
        let key = std::ptr::from_ref(leaf.body);
        let (_, contour) = match self.entries.entry(key) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert((leaf.body, Arc::new(leaf.contour()?))),
        };
        Ok((
            Motion::curve(Arc::clone(contour), leaf.clock.affine, binding),
            Some(leaf.clock),
        ))
    }
}

enum Value<'a> {
    Normalized(Signal<'a>),
    Native(f32),
}

#[derive(Clone, Copy)]
pub(in crate::material) struct Reading<'a> {
    project: &'a Project,
    step: Option<u64>,
    live: &'a [(ParamRef, f32)],
    depth: usize,
    clock: ValueClock,
}

impl Project {
    pub(in crate::material) fn reading<'a>(
        &'a self,
        step: Option<u64>,
        live: &'a [(ParamRef, f32)],
    ) -> Reading<'a> {
        Reading {
            project: self,
            step,
            live,
            depth: 0,
            clock: ValueClock::point(step.unwrap_or(0) as f64),
        }
    }
}

impl<'a> Reading<'a> {
    pub(super) fn at(mut self, pos: f64, until: f64) -> Self {
        self.clock = ValueClock {
            until,
            ..ValueClock::point(pos)
        };
        self
    }
    pub(in crate::material) fn fallback(self, project: &'a Project) -> Self {
        Self { project, ..self }
    }

    fn driven(self, address: ParamRef) -> Result<Option<Signal<'a>>> {
        if let Some(value) = lookup_live_value(self.live, address) {
            return Ok(Some(Signal::Fixed(value)));
        }
        let (Some(step), Some(driver)) = (self.step, self.project.driver(address)) else {
            return Ok(None);
        };
        let span = self.project.value_span_depth(
            driver.node,
            self.clock,
            self.project.reading(Some(step), self.live),
            self.project.override_scope_at(step),
            self.depth,
            &mut |_, _| {},
        )?;
        Ok(Some(Signal::Curve(span, None)))
    }

    fn pin(self, address: ParamRef) -> Option<f32> {
        self.project.section_value_at(address, self.step?)
    }

    fn trim(self, address: ParamRef) -> Result<Option<Value<'a>>> {
        if let Some(native) = self.pin(address) {
            return Ok(Some(Value::Native(native)));
        }
        let Some((mac, binding)) = self.project.controlling_macro(address) else {
            return Ok(None);
        };
        // A Macro can drive a destination, but never another Macro.
        let source = ParamRef::Macro { index: mac.index };
        let control = self
            .driven(source)?
            .unwrap_or_else(|| Signal::Fixed(self.pin(source).unwrap_or(mac.value)));
        Ok(Some(Value::Normalized(control.bind(*binding))))
    }

    fn dynamic(self, address: ParamRef) -> Result<Option<Value<'a>>> {
        if let Some(span) = self.driven(address)? {
            return Ok(Some(Value::Normalized(span)));
        }
        self.trim(address)
    }

    fn split_gain(self, address: ParamRef) -> bool {
        address.is_out_gain() && self.project.driver(address).is_some()
    }

    pub(in crate::material) fn gain_scale(self, address: ParamRef) -> Result<Signal<'a>> {
        if self.split_gain(address) {
            return Ok(self.driven(address)?.unwrap_or(Signal::Fixed(1.0)));
        }
        Ok(Signal::Fixed(1.0))
    }

    fn effective_gain(self, address: ParamRef) -> Option<f32> {
        let trim = match self.trim(address).ok()? {
            Some(Value::Native(native)) => native,
            Some(Value::Normalized(span)) => OutParam::Gain.denormalize(span.value().ok()?),
            None => self.project.read_param_native(address)?,
        };
        Some(
            (trim * self.gain_scale(address).ok()?.value().ok()?)
                .clamp(0., crate::mixer::MAX_CHANNEL_GAIN),
        )
    }

    pub(super) fn native_override(self, address: ParamRef) -> Option<f32> {
        if self.split_gain(address) {
            return self.effective_gain(address);
        }
        match self.dynamic(address).ok()?? {
            Value::Normalized(span) => self.project.denormalize_param(address, span.value().ok()?),
            Value::Native(native) => Some(native),
        }
    }

    pub(super) fn normalized(self, address: ParamRef) -> Option<f32> {
        if self.split_gain(address) {
            return self
                .effective_gain(address)
                .map(|gain| OutParam::Gain.normalize(gain));
        }
        self.control(address).ok()??.value().ok()
    }

    /// Gain here is the fader trim. The mixer applies its independent
    /// multiplicative scale after the fader taper.
    pub(in crate::material) fn control(self, address: ParamRef) -> Result<Option<Signal<'a>>> {
        let value = if self.split_gain(address) {
            self.trim(address)?
        } else {
            self.dynamic(address)?
        };
        Ok(match value {
            Some(Value::Normalized(span)) => Some(span),
            Some(Value::Native(native)) => self
                .project
                .normalize_param_native(address, native)
                .map(Signal::Fixed),
            None => self.project.written_normalized(address).map(Signal::Fixed),
        })
    }

    pub(in crate::material) fn marker(self, address: ParamRef) -> Result<FrameValue<Signal<'a>>> {
        Ok(match self.dynamic(address)? {
            Some(Value::Normalized(span)) => FrameValue::Normalized(span),
            Some(Value::Native(frame)) => FrameValue::Native(frame.round() as usize),
            None => FrameValue::Written,
        })
    }

    /// A shift can itself read a curve through a Macro. Keep the graph
    /// traversal budget across that edge just as for a direct input.
    pub(super) fn node(
        self,
        node: Id,
        param: NodeParam,
        written: f32,
        depth: usize,
    ) -> Result<f32> {
        let address = ParamRef::Node { node, param };
        Ok(match (Self { depth, ..self }).dynamic(address)? {
            Some(Value::Normalized(span)) => param.denormalize(span.value()?),
            Some(Value::Native(native)) => native,
            None => written,
        })
    }
}
