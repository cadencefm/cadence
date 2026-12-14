//! The material graph's static structure: each node's type and period, which nodes point at
//! which, the scoped overrides, and the one walker over reachable stages.
use crate::material::{
    Boundary, ConductorAnchor, Consumer, Id, Node, NodeBody, NodeOverrideScope, NodeType, Project,
    TransformOp, ValuePoint, MAX_DEPTH,
};
use anyhow::{ensure, Context, Result};
use cadence_music::event::NoteEvent;
use cadence_sound::mixer::{EffectKind, ValueMode};
use std::collections::{HashMap, HashSet};

/// What a chain takes from the conductor/voice context around it. `false` where an active
/// (non-bypassed) transform in the chain sets its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inheritance {
    pub harmony: bool,
    pub feel: bool,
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
}
