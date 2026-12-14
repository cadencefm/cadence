//! Every node of a song as one value: a graph in which each node has a kind and a
//! period, and nothing reads what is not there.
//!
//! [`Nodes`] is always whole. To change it, take a [`Draft`], change the draft, and
//! [`Draft::finish`] it: the only way back to `Nodes`.

use super::kind::{Kind, Need, Side};
use super::node::{self, Body, Node, NodeName};
use cadence_id::NodeId;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;

/// The most nodes a song holds.
pub const MAX_NODES: usize = 4096;

/// The most nodes between a node and the farthest source it is made from, itself
/// included.
pub const MAX_DEPTH: usize = 32;

/// What a node yields and how it comes round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub kind: Kind,
    /// How many steps it takes to come round to where it started.
    pub period: u64,
    /// How many steps one pass of it is: the steps a node of notes is written over, and
    /// the period of any other. Notes that sound only on some turns make the period
    /// several passes.
    pub length: u64,
    /// Whether it is the same every time it comes round. A chance, an arpeggio in
    /// random order and a note with a probability draw by the clock, which does not
    /// come round.
    pub repeats: bool,
}

/// Why a node has no kind or no period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mistyped {
    /// A node that is read and is not there.
    Missing(NodeId),
    /// A node that reads itself, directly or through others.
    Cycle(NodeId),
    /// A chain of nodes longer than [`MAX_DEPTH`].
    TooDeep,
    /// A node whose main input's kind does not offer what it needs.
    Lacks {
        node: NodeId,
        need: Need,
        kind: Kind,
    },
    /// A node with a side input of the wrong kind.
    Side {
        node: NodeId,
        want: Side,
        kind: Kind,
    },
    /// A node whose period is more than can be counted.
    TooLong(NodeId),
    /// A variation that changes a step past the end of what it varies.
    StepOutside { node: NodeId, step: u32 },
}

/// Why a change to the nodes was not made.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// There are [`MAX_NODES`] already.
    Full,
    /// Two nodes with one identity.
    Twice(NodeId),
    /// Two nodes with one name.
    NameTaken(NodeName),
    /// No such node.
    Absent(NodeId),
    /// A node is read by another and is not there.
    Read { node: NodeId, by: NodeId },
    /// A node offered as a stage that reads nothing to come after.
    NotAStage(NodeId),
    /// A change one node refused.
    Node { node: NodeId, why: node::Refused },
    /// The graph would not resolve.
    Mistyped(Mistyped),
}

impl From<Mistyped> for Refused {
    fn from(mistyped: Mistyped) -> Self {
        Self::Mistyped(mistyped)
    }
}

/// One change to the nodes of a song.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Adds a node.
    Add(Node),
    /// Adds a node as a stage after its main input: every node that read the input
    /// reads the stage, and the stage reads the input.
    InsertStage(Node),
    /// Adds a copy of a node as it now is, under another identity and name.
    Fork {
        of: NodeId,
        id: NodeId,
        name: Option<NodeName>,
    },
    /// Takes a node away.
    Remove(NodeId),
    /// Changes one node.
    Node { node: NodeId, edit: node::Edit },
}

/// The nodes of a graph or of a draft of one, to read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    nodes: Vec<Node>,
}

/// One walk of the graph. What it has resolved is remembered by depth as well as by
/// node, so a node shared by two chains is still held to the limit on the longer.
struct Walk<'a, F> {
    nodes: &'a Graph,
    replaced: F,
    path: Vec<NodeId>,
    seen: HashMap<(NodeId, usize), Resolved>,
}

impl<F: Fn(NodeId) -> Option<NodeId>> Walk<'_, F> {
    fn resolve(&mut self, id: NodeId, depth: usize) -> Result<Resolved, Mistyped> {
        if depth >= MAX_DEPTH {
            return Err(Mistyped::TooDeep);
        }
        if let Some(&resolved) = self.seen.get(&(id, depth)) {
            return Ok(resolved);
        }
        if self.path.contains(&id) {
            return Err(Mistyped::Cycle(id));
        }
        self.path.push(id);
        let resolved = match (self.replaced)(id) {
            Some(_) if self.path.len() > MAX_DEPTH => Err(Mistyped::TooDeep),
            Some(replacement) => self.resolve(replacement, depth),
            None => self.define(id, depth),
        };
        self.path.pop();
        let resolved = resolved?;
        self.seen.insert((id, depth), resolved);
        Ok(resolved)
    }

    fn define(&mut self, id: NodeId, depth: usize) -> Result<Resolved, Mistyped> {
        let node = self.nodes.get(id).ok_or(Mistyped::Missing(id))?;
        let (kind, period, written, repeats) = match node.body() {
            Body::Notes {
                length_steps,
                events,
            } => (
                Kind::Notes,
                Body::turns(events.iter())
                    .and_then(|turns| turns.checked_mul(u64::from(*length_steps))),
                Some(u64::from(*length_steps)),
                Body::certain(events.iter()),
            ),
            Body::Rhythm { steps } => (Kind::Rhythm, Some(steps.len() as u64), None, true),
            Body::Values { unit, period, .. } | Body::SeededValues { unit, period, .. } => {
                (Kind::Values(*unit), Some(u64::from(*period)), None, true)
            }
            Body::Euclidean { steps, .. } => (Kind::Rhythm, Some(u64::from(*steps)), None, true),
            Body::Variation { base, changes } => {
                let base = self.resolve(*base, depth + 1)?;
                if !base.kind.offers(Need::Notes) {
                    return Err(Mistyped::Lacks {
                        node: id,
                        need: Need::Notes,
                        kind: base.kind,
                    });
                }
                if let Some(outside) = changes
                    .iter()
                    .find(|change| u64::from(change.step) >= base.period)
                {
                    return Err(Mistyped::StepOutside {
                        node: id,
                        step: outside.step,
                    });
                }
                let events = || changes.iter().flat_map(|change| change.events.iter());
                let period = Body::turns(events()).and_then(|turns| turns.checked_mul(base.period));
                let repeats = base.repeats && Body::certain(events());
                (Kind::Notes, period, None, repeats)
            }
            Body::Apply {
                transform,
                bypassed,
                main,
                sides,
            } => {
                let kind = transform.kind();
                let main = self.resolve(*main, depth + 1)?;
                if !main.kind.offers(kind.needs()) {
                    return Err(Mistyped::Lacks {
                        node: id,
                        need: kind.needs(),
                        kind: main.kind,
                    });
                }
                let want = kind.sides().each;
                let mut periods = Vec::with_capacity(sides.len());
                let mut sides_repeat = true;
                for &side in sides {
                    let side = self.resolve(side, depth + 1)?;
                    if !want.accepts(side.kind, main.kind) {
                        return Err(Mistyped::Side {
                            node: id,
                            want,
                            kind: side.kind,
                        });
                    }
                    periods.push(side.period);
                    sides_repeat &= side.repeats;
                }
                let (period, repeats) = if *bypassed {
                    (Some(main.period), main.repeats)
                } else {
                    let period = transform.period(main.period, &periods);
                    (period, main.repeats && sides_repeat && transform.repeats())
                };
                (kind.yields(main.kind), period, None, repeats)
            }
        };
        match period {
            Some(period) if period > 0 => Ok(Resolved {
                kind,
                period,
                length: written.unwrap_or(period),
                repeats,
            }),
            _ => Err(Mistyped::TooLong(id)),
        }
    }
}

impl Graph {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The nodes, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &Node> + '_ {
        self.nodes.iter()
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id() == id)
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    /// The lowest identity no node has had the chance to take.
    pub fn next_id(&self) -> Option<NodeId> {
        NodeId::after(self.nodes.iter().map(Node::id))
    }

    /// The nodes that read `id` directly.
    pub fn readers(&self, id: NodeId) -> impl Iterator<Item = &Node> + '_ {
        self.nodes
            .iter()
            .filter(move |node| node.body().inputs().any(|input| input == id))
    }

    /// Whether `node` is `other` or is made from it at any remove, through every input.
    /// Where `replaced` has one node read in place of another, both count: the node
    /// that is named and the one read for it.
    pub fn draws_on(
        &self,
        node: NodeId,
        other: NodeId,
        replaced: impl Fn(NodeId) -> Option<NodeId>,
    ) -> bool {
        let mut pending = vec![node];
        let mut seen = HashSet::new();
        while let Some(mut id) = pending.pop() {
            loop {
                if id == other {
                    return true;
                }
                if !seen.insert(id) {
                    break;
                }
                match replaced(id) {
                    Some(stand_in) => id = stand_in,
                    None => {
                        let read = self.get(id).map(|node| node.body().inputs());
                        pending.extend(read.into_iter().flatten());
                        break;
                    }
                }
            }
        }
        false
    }

    /// What a node yields and how it comes round.
    pub fn resolve(&self, id: NodeId) -> Result<Resolved, Mistyped> {
        self.resolve_where(id, |_| None)
    }

    /// The same where some nodes are stood in for by others: wherever a node is read,
    /// what `replaced` gives for it is read in its place.
    pub fn resolve_where(
        &self,
        id: NodeId,
        replaced: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<Resolved, Mistyped> {
        self.walk(replaced).resolve(id, 0)
    }

    /// Whether every node resolves where some are stood in for by others.
    pub fn resolves_where(
        &self,
        replaced: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<(), Mistyped> {
        let mut walk = self.walk(replaced);
        self.nodes
            .iter()
            .try_for_each(|node| walk.resolve(node.id(), 0).map(drop))
    }

    fn walk<F: Fn(NodeId) -> Option<NodeId>>(&self, replaced: F) -> Walk<'_, F> {
        Walk {
            nodes: self,
            replaced,
            path: Vec::new(),
            seen: HashMap::new(),
        }
    }

    /// The first thing that keeps these nodes from being a graph.
    fn broken(&self) -> Option<Refused> {
        if self.nodes.len() > MAX_NODES {
            return Some(Refused::Full);
        }
        let mut ids = HashSet::with_capacity(self.nodes.len());
        let mut names = HashSet::new();
        for node in &self.nodes {
            if !ids.insert(node.id()) {
                return Some(Refused::Twice(node.id()));
            }
            if let Some(name) = node.name().filter(|name| !names.insert(name.as_str())) {
                return Some(Refused::NameTaken(name.clone()));
            }
        }
        for node in &self.nodes {
            if let Some(gone) = node.body().inputs().find(|input| !ids.contains(input)) {
                return Some(Refused::Read {
                    node: gone,
                    by: node.id(),
                });
            }
        }
        self.resolves_where(|_| None).err().map(Refused::Mistyped)
    }
}

/// The nodes of a song. Every one resolves: [`Graph::resolve`] answers for each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nodes(Graph);

impl Deref for Nodes {
    type Target = Graph;

    fn deref(&self) -> &Graph {
        &self.0
    }
}

impl Nodes {
    /// These nodes as a graph, when no two share an identity or a name and every one
    /// resolves.
    pub fn new(nodes: Vec<Node>) -> Result<Self, Refused> {
        Draft(Graph { nodes }).finish()
    }

    /// A copy to change.
    pub fn draft(&self) -> Draft {
        Draft(self.0.clone())
    }
}

/// Nodes being changed. They need not make a graph until the draft is finished.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft(Graph);

impl Deref for Draft {
    type Target = Graph;

    fn deref(&self) -> &Graph {
        &self.0
    }
}

impl Draft {
    /// The graph this draft has become, when it is one.
    pub fn finish(self) -> Result<Nodes, Refused> {
        match self.0.broken() {
            Some(refused) => Err(refused),
            None => Ok(Nodes(self.0)),
        }
    }

    /// Makes one change, or refuses it and stays as it was. What it leaves need not be
    /// a graph: that is for [`Draft::finish`] to say.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::Add(node) => self.add(node),
            Edit::InsertStage(stage) => {
                let id = stage.id();
                let after = stage.body().main().ok_or(Refused::NotAStage(id))?;
                if !self.contains(after) {
                    return Err(Refused::Absent(after));
                }
                if self.contains(id) {
                    return Err(Refused::Twice(id));
                }
                // The stage is not among them yet, so it goes on reading its input.
                let readers = self.0.nodes.iter_mut();
                readers.for_each(|held| held.read_instead(after, id));
                self.0.nodes.push(stage);
                Ok(())
            }
            Edit::Fork { of, id, name } => {
                let copy = self.get(of).ok_or(Refused::Absent(of))?.copy_as(id, name);
                self.add(copy)
            }
            Edit::Remove(id) => self.take(id).map(drop),
            Edit::Node { node, edit } => {
                let held = self.0.nodes.iter_mut().find(|held| held.id() == node);
                let held = held.ok_or(Refused::Absent(node))?;
                held.apply(edit).map_err(|why| Refused::Node { node, why })
            }
        }
    }

    fn add(&mut self, node: Node) -> Result<(), Refused> {
        if self.contains(node.id()) {
            return Err(Refused::Twice(node.id()));
        }
        self.0.nodes.push(node);
        Ok(())
    }

    fn take(&mut self, id: NodeId) -> Result<Node, Refused> {
        let at = self.0.nodes.iter().position(|node| node.id() == id);
        at.map(|at| self.0.nodes.remove(at))
            .ok_or(Refused::Absent(id))
    }

    /// Takes away every node with no name that nothing reads: no node here, and
    /// nothing `outside` the graph. What that leaves unread goes too. Gives the
    /// identities of those taken.
    pub(crate) fn drop_unread(&mut self, outside: &HashSet<NodeId>) -> Vec<NodeId> {
        let mut dropped = Vec::new();
        loop {
            let nodes = self.0.nodes.iter();
            let inside: HashSet<NodeId> = nodes.flat_map(|node| node.body().inputs()).collect();
            let before = dropped.len();
            self.0.nodes.retain(|node| {
                let id = node.id();
                let kept = node.name().is_some() || outside.contains(&id) || inside.contains(&id);
                if !kept {
                    dropped.push(id);
                }
                kept
            });
            if dropped.len() == before {
                return dropped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::kind::ValueUnit;
    use super::super::transform::{ArpMode, NodeParam, Transform};
    use super::*;
    use cadence_id::id;
    use cadence_music::curve::{Point, ValueMode};
    use cadence_music::event::{NoteEvent, NoteGate, StepChange, StepCondition, Velocity};
    use cadence_notation::name;
    use cadence_sound::param::ParamError;

    fn node(number: u64) -> NodeId {
        NodeId::new(number).unwrap()
    }

    const NOTES: NodeId = id!(NodeId(1));
    const RHYTHM: NodeId = id!(NodeId(2));
    const DEGREES: NodeId = id!(NodeId(3));
    const SHARE: NodeId = id!(NodeId(4));
    const NEXT: NodeId = id!(NodeId(5));

    fn notes(length_steps: u32) -> Body {
        Body::Notes {
            length_steps,
            events: vec![NoteEvent::degree(0, 0)],
        }
    }

    fn curve(unit: ValueUnit, period: u32) -> Body {
        Body::Values {
            unit,
            period,
            mode: ValueMode::Hold,
            points: vec![Point {
                step: 0,
                value: 0.0,
            }],
        }
    }

    fn apply(transform: Transform, main: NodeId, sides: &[NodeId]) -> Body {
        Body::Apply {
            transform,
            bypassed: false,
            main,
            sides: sides.to_vec(),
        }
    }

    fn made(id: NodeId, body: Body) -> Node {
        Node::new(id, None, body).unwrap()
    }

    /// Notes over 16 steps, a rhythm over 3, a degree curve over 8 and a share over 12.
    fn sources() -> Nodes {
        Nodes::new(vec![
            made(NOTES, notes(16)),
            made(
                RHYTHM,
                Body::Rhythm {
                    steps: vec![true, false, false],
                },
            ),
            made(DEGREES, curve(ValueUnit::Degrees, 8)),
            made(SHARE, curve(ValueUnit::Normalized, 12)),
        ])
        .unwrap()
    }

    fn resolved(kind: Kind, period: u64) -> Result<Resolved, Mistyped> {
        Ok(Resolved {
            kind,
            period,
            length: period,
            repeats: true,
        })
    }

    /// The graph these edits leave, when each is made and it is still one.
    fn changed(nodes: &Nodes, edits: impl IntoIterator<Item = Edit>) -> Result<Nodes, Refused> {
        let mut draft = nodes.draft();
        for edit in edits {
            draft.apply(edit)?;
        }
        draft.finish()
    }

    /// The graph with one more node.
    fn with(nodes: &Nodes, node: Node) -> Result<Nodes, Refused> {
        changed(nodes, [Edit::Add(node)])
    }

    fn on(node: NodeId, edit: node::Edit) -> Edit {
        Edit::Node { node, edit }
    }

    #[test]
    fn a_source_has_its_own_kind_and_period() {
        let nodes = sources();
        assert_eq!(nodes.resolve(NOTES), resolved(Kind::Notes, 16));
        assert_eq!(nodes.resolve(RHYTHM), resolved(Kind::Rhythm, 3));
        assert_eq!(
            nodes.resolve(DEGREES),
            resolved(Kind::Values(ValueUnit::Degrees), 8)
        );
        assert_eq!(nodes.resolve(NEXT), Err(Mistyped::Missing(NEXT)));
        assert_eq!(nodes.next_id(), Some(NEXT));

        let third_time = NoteEvent::degree(0, 0).with_condition(StepCondition::new(1, 3).unwrap());
        let conditional = Body::Notes {
            length_steps: 16,
            events: vec![third_time],
        };
        let nodes = with(&nodes, made(NEXT, conditional)).unwrap();
        let every_third = Resolved {
            kind: Kind::Notes,
            period: 48,
            length: 16,
            repeats: true,
        };
        assert_eq!(nodes.resolve(NEXT), Ok(every_third));
        // A stage over it is as long as it takes to come round.
        let after = node(6);
        let shifted = apply(Transform::Shift { steps: 1 }, NEXT, &[]);
        let nodes = with(&nodes, made(after, shifted)).unwrap();
        assert_eq!(nodes.resolve(after), resolved(Kind::Notes, 48));
    }

    #[test]
    fn what_is_left_to_chance_does_not_repeat() {
        let nodes = sources();
        let repeats = |nodes: &Nodes, id| nodes.resolve(id).map(|resolved| resolved.repeats);
        let chance = Transform::Chance {
            probability: 0.5,
            seed: 1,
        };
        let random = Transform::Arp {
            mode: ArpMode::Random,
            rate: 2,
        };
        let upward = Transform::Arp {
            mode: ArpMode::Up,
            rate: 2,
        };
        for (transform, same) in [(chance.clone(), false), (random, false), (upward, true)] {
            let nodes = with(&nodes, made(NEXT, apply(transform, NOTES, &[]))).unwrap();
            assert_eq!(repeats(&nodes, NEXT), Ok(same));
        }

        // Whatever reads it does not repeat either, by its main input or by a side.
        let after = node(6);
        let nodes = with(&nodes, made(NEXT, apply(chance, RHYTHM, &[]))).unwrap();
        let masked = with(&nodes, made(after, apply(Transform::Mask, NOTES, &[NEXT]))).unwrap();
        assert_eq!(repeats(&masked, after), Ok(false));
        // Switched off, it passes its main input through and the side is not heard.
        let off = on(after, node::Edit::Bypass(true));
        let masked = changed(&masked, [off]).unwrap();
        assert_eq!(repeats(&masked, after), Ok(true));

        let maybe = NoteEvent::degree(0, 0).with_probability(0.5).unwrap();
        let unsure = Body::Notes {
            length_steps: 4,
            events: vec![maybe.clone()],
        };
        let nodes = with(&sources(), made(NEXT, unsure)).unwrap();
        assert_eq!(repeats(&nodes, NEXT), Ok(false));
        let varied = Body::Variation {
            base: NOTES,
            changes: vec![StepChange::events(0, vec![maybe])],
        };
        let nodes = with(&sources(), made(NEXT, varied)).unwrap();
        assert_eq!(repeats(&nodes, NEXT), Ok(false));
        assert_eq!(repeats(&nodes, NOTES), Ok(true));
    }

    #[test]
    fn a_node_draws_on_what_it_is_made_from_and_on_what_stands_in() {
        let nodes = sources();
        let masked = with(&nodes, made(NEXT, apply(Transform::Mask, NOTES, &[RHYTHM]))).unwrap();
        let alone = |_| None;
        assert!(masked.draws_on(NEXT, NEXT, alone));
        assert!(masked.draws_on(NEXT, NOTES, alone));
        assert!(masked.draws_on(NEXT, RHYTHM, alone));
        assert!(!masked.draws_on(NEXT, SHARE, alone));
        assert!(!masked.draws_on(NOTES, NEXT, alone));

        // Where another rhythm stands in, both the one named and the one read count,
        // and so does what the one read is made from.
        let other = node(6);
        let turned = node(7);
        let hits = Body::Rhythm {
            steps: vec![true, true],
        };
        let reversed = apply(Transform::Reverse, other, &[]);
        let edits = [
            Edit::Add(made(other, hits)),
            Edit::Add(made(turned, reversed)),
        ];
        let masked = changed(&masked, edits).unwrap();
        let stood_in = |id| (id == RHYTHM).then_some(turned);
        assert!(masked.draws_on(NEXT, RHYTHM, stood_in));
        assert!(masked.draws_on(NEXT, turned, stood_in));
        assert!(masked.draws_on(NEXT, other, stood_in));
        assert!(!masked.draws_on(NEXT, other, alone));
    }

    #[test]
    fn a_node_passes_on_its_main_input_and_sides_of_the_same_kind() {
        let carried = |body: Body| body.carried().collect::<Vec<_>>();
        assert_eq!(carried(notes(16)), []);
        assert_eq!(carried(apply(Transform::Mask, NOTES, &[RHYTHM])), [NOTES]);
        assert_eq!(
            carried(apply(Transform::Stack, NOTES, &[NEXT])),
            [NOTES, NEXT]
        );
        let every = Transform::Every { interval: 2 };
        assert_eq!(carried(apply(every, NOTES, &[NEXT])), [NOTES, NEXT]);
        // Notes made of a curve pass on neither the curve nor the rhythm.
        let made_notes = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::clamped(0.8),
            gate: NoteGate::clamped(1.0),
        };
        assert_eq!(carried(apply(made_notes, DEGREES, &[RHYTHM])), []);
        let varied = Body::Variation {
            base: NOTES,
            changes: Vec::new(),
        };
        assert_eq!(carried(varied), [NOTES]);
        let off = Body::Apply {
            transform: Transform::Follow,
            bypassed: true,
            main: NOTES,
            sides: vec![DEGREES],
        };
        assert_eq!(carried(off), [NOTES]);
    }

    #[test]
    fn a_transform_is_typed_by_what_it_needs_and_what_its_sides_must_be() {
        let nodes = sources();
        let put =
            |body: Body| with(&nodes, made(NEXT, body)).map(|nodes| nodes.resolve(NEXT).unwrap());
        let lacks = |need, kind| {
            Err(Refused::Mistyped(Mistyped::Lacks {
                node: NEXT,
                need,
                kind,
            }))
        };
        let side = |want, kind| {
            Err(Refused::Mistyped(Mistyped::Side {
                node: NEXT,
                want,
                kind,
            }))
        };
        let (degrees, share) = (ValueUnit::Degrees, ValueUnit::Normalized);
        let ok = |kind, period| resolved(kind, period).map_err(Refused::from);

        assert_eq!(
            put(apply(Transform::Reverse, DEGREES, &[])),
            ok(Kind::Values(degrees), 8)
        );
        assert_eq!(
            put(apply(Transform::Follow, NOTES, &[DEGREES])),
            ok(Kind::Notes, 16)
        );
        assert_eq!(
            put(apply(Transform::Follow, NOTES, &[SHARE])),
            side(Side::Curve(degrees), Kind::Values(share))
        );
        assert_eq!(
            put(apply(Transform::Follow, RHYTHM, &[DEGREES])),
            lacks(Need::Notes, Kind::Rhythm)
        );
        assert_eq!(
            put(apply(Transform::Mask, NOTES, &[RHYTHM])),
            ok(Kind::Notes, 48)
        );
        assert_eq!(
            put(apply(Transform::Mask, NOTES, &[SHARE])),
            side(Side::Gate, Kind::Values(share))
        );
        let chance = Transform::Chance {
            probability: 0.5,
            seed: 1,
        };
        let by_chance = Resolved {
            kind: Kind::Rhythm,
            period: 3,
            length: 3,
            repeats: false,
        };
        assert_eq!(put(apply(chance.clone(), RHYTHM, &[])), Ok(by_chance));
        assert_eq!(
            put(apply(chance, SHARE, &[])),
            lacks(Need::Occurrences, Kind::Values(share))
        );
        assert_eq!(
            put(apply(Transform::Transpose { semitones: 12 }, RHYTHM, &[])),
            lacks(Need::Pitch, Kind::Rhythm)
        );
        let from_values = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: cadence_music::event::Velocity::DEFAULT,
            gate: cadence_music::event::NoteGate::DEFAULT,
        };
        assert_eq!(
            put(apply(from_values.clone(), DEGREES, &[RHYTHM])),
            ok(Kind::Notes, 24)
        );
        assert_eq!(
            put(apply(from_values, NOTES, &[RHYTHM])),
            lacks(Need::Curve(degrees), Kind::Notes)
        );
        assert_eq!(
            put(apply(Transform::Stack, RHYTHM, &[RHYTHM])),
            ok(Kind::Rhythm, 3)
        );
        assert_eq!(
            put(apply(Transform::Stack, RHYTHM, &[NOTES])),
            side(Side::Same, Kind::Notes)
        );
        assert_eq!(
            put(apply(Transform::Concat, SHARE, &[SHARE])),
            ok(Kind::Values(share), 24)
        );
        assert_eq!(
            put(apply(Transform::Shape, NOTES, &[SHARE, SHARE])),
            ok(Kind::Notes, 48)
        );
    }

    #[test]
    fn a_transform_switched_off_passes_its_main_input_through() {
        let nodes = with(
            &sources(),
            made(NEXT, apply(Transform::Mask, NOTES, &[RHYTHM])),
        )
        .unwrap();
        assert_eq!(nodes.resolve(NEXT), resolved(Kind::Notes, 48));
        let nodes = changed(&nodes, [on(NEXT, node::Edit::Bypass(true))]).unwrap();
        assert_eq!(nodes.resolve(NEXT), resolved(Kind::Notes, 16));
        assert!(nodes.get(NEXT).unwrap().body().is_bypassed());
    }

    #[test]
    fn a_draft_that_is_not_a_graph_does_not_finish() {
        let nodes = sources();
        assert_eq!(
            with(&nodes, made(NEXT, apply(Transform::Reverse, NEXT, &[]))),
            Err(Refused::Mistyped(Mistyped::Cycle(NEXT)))
        );
        assert_eq!(
            with(&nodes, made(NEXT, apply(Transform::Reverse, node(9), &[]))),
            Err(Refused::Read {
                node: node(9),
                by: NEXT
            })
        );
        let named = with(
            &nodes,
            Node::new(NEXT, Some(name!("Lead")), notes(4)).unwrap(),
        )
        .unwrap();
        assert_eq!(
            changed(
                &named,
                [on(RHYTHM, node::Edit::Rename(Some(name!("Lead"))))]
            ),
            Err(Refused::NameTaken(name!("Lead")))
        );
        assert_eq!(changed(&named, [Edit::Remove(NEXT)]), Ok(nodes.clone()));

        let masked = with(&nodes, made(NEXT, apply(Transform::Mask, NOTES, &[RHYTHM]))).unwrap();
        assert_eq!(
            changed(&masked, [Edit::Remove(RHYTHM)]),
            Err(Refused::Read {
                node: RHYTHM,
                by: NEXT
            })
        );
        let both = changed(&masked, [Edit::Remove(RHYTHM), Edit::Remove(NEXT)]);
        assert_eq!(both.map(|nodes| nodes.len()), Ok(3));
        let degrees = node::Edit::Redefine(curve(ValueUnit::Degrees, 4));
        assert_eq!(
            changed(&masked, [on(RHYTHM, degrees)]),
            Err(Refused::Mistyped(Mistyped::Side {
                node: NEXT,
                want: Side::Gate,
                kind: Kind::Values(ValueUnit::Degrees)
            }))
        );
        assert_eq!(masked.resolve(RHYTHM), resolved(Kind::Rhythm, 3));

        let mut draft = masked.draft();
        assert_eq!(
            draft.apply(Edit::Remove(node(9))),
            Err(Refused::Absent(node(9)))
        );
        let transpose = node::Edit::Set {
            param: NodeParam::Transpose,
            value: 1.0,
        };
        assert_eq!(
            draft.apply(on(node(9), transpose.clone())),
            Err(Refused::Absent(node(9)))
        );
        assert_eq!(
            draft.apply(on(NEXT, transpose)),
            Err(Refused::Node {
                node: NEXT,
                why: node::Refused::Param(ParamError::Absent)
            })
        );
        assert_eq!(
            draft.apply(Edit::Add(made(NOTES, notes(4)))),
            Err(Refused::Twice(NOTES))
        );
        assert_eq!(draft, masked.draft());
        let twice = vec![made(NOTES, notes(4)), made(NOTES, notes(8))];
        assert_eq!(Nodes::new(twice), Err(Refused::Twice(NOTES)));
    }

    #[test]
    fn a_stage_goes_between_its_input_and_what_read_it() {
        let masked = made(NEXT, apply(Transform::Mask, NOTES, &[RHYTHM]));
        let nodes = with(&sources(), masked).unwrap();
        let (stage, copy) = (node(6), node(7));
        let reversed = made(stage, apply(Transform::Reverse, NOTES, &[]));
        let staged = changed(&nodes, [Edit::InsertStage(reversed.clone())]).unwrap();
        let reads = |nodes: &Nodes, id| {
            let inputs = nodes.get(id).unwrap().body().inputs();
            inputs.collect::<Vec<_>>()
        };
        assert_eq!(reads(&staged, NEXT), [stage, RHYTHM]);
        assert_eq!(reads(&staged, stage), [NOTES]);
        assert_eq!(
            staged.readers(NOTES).map(Node::id).collect::<Vec<_>>(),
            [stage]
        );

        // A stage after a side input is read as that side, and one that fits nowhere
        // keeps the draft from finishing.
        let thinned = made(
            stage,
            apply(
                Transform::Chance {
                    probability: 0.5,
                    seed: 1,
                },
                RHYTHM,
                &[],
            ),
        );
        let staged = changed(&nodes, [Edit::InsertStage(thinned)]).unwrap();
        assert_eq!(reads(&staged, NEXT), [NOTES, stage]);
        let lifted = made(
            stage,
            apply(Transform::Transpose { semitones: 12 }, RHYTHM, &[]),
        );
        assert!(matches!(
            changed(&nodes, [Edit::InsertStage(lifted)]),
            Err(Refused::Mistyped(Mistyped::Lacks { .. }))
        ));

        let mut draft = nodes.draft();
        let source = made(stage, notes(4));
        assert_eq!(
            draft.apply(Edit::InsertStage(source)),
            Err(Refused::NotAStage(stage))
        );
        let nowhere = made(stage, apply(Transform::Reverse, node(9), &[]));
        assert_eq!(
            draft.apply(Edit::InsertStage(nowhere)),
            Err(Refused::Absent(node(9)))
        );
        let taken = made(NEXT, apply(Transform::Reverse, NOTES, &[]));
        assert_eq!(
            draft.apply(Edit::InsertStage(taken)),
            Err(Refused::Twice(NEXT))
        );
        assert_eq!(draft, nodes.draft());

        // A fork is the node as it now is, under another identity and name.
        let fork = Edit::Fork {
            of: NEXT,
            id: copy,
            name: Some(name!("Take 2")),
        };
        let forked = changed(&nodes, [Edit::InsertStage(reversed), fork.clone()]).unwrap();
        let held = forked.get(copy).unwrap();
        assert_eq!(held.name(), Some(&name!("Take 2")));
        assert_eq!(held.body(), forked.get(NEXT).unwrap().body());
        assert_eq!(reads(&forked, copy), [stage, RHYTHM]);
        assert_eq!(draft.apply(fork.clone()), Ok(()));
        assert_eq!(draft.apply(fork), Err(Refused::Twice(copy)));
        let of_nothing = Edit::Fork {
            of: node(9),
            id: node(8),
            name: None,
        };
        assert_eq!(draft.apply(of_nothing), Err(Refused::Absent(node(9))));
    }

    #[test]
    fn a_setting_that_changes_the_period_is_resolved_again() {
        let scale = Transform::TimeScale { num: 1, den: 1 };
        let nodes = with(&sources(), made(NEXT, apply(scale, NOTES, &[]))).unwrap();
        let set = |nodes: &Nodes, param, value| {
            changed(nodes, [on(NEXT, node::Edit::Set { param, value })]).unwrap()
        };
        let nodes = set(&nodes, NodeParam::TimeDen, 2.0);
        assert_eq!(nodes.resolve(NEXT), resolved(Kind::Notes, 32));
        let nodes = set(&nodes, NodeParam::TimeNum, 4.0);
        assert_eq!(nodes.resolve(NEXT), resolved(Kind::Notes, 8));
        assert!(NodeParam::TimeNum.is_structural() && !NodeParam::Transpose.is_structural());
    }

    #[test]
    fn a_chain_is_held_to_its_depth_however_its_nodes_are_shared() {
        let mut chain = vec![made(node(1), notes(16))];
        for number in 2..=(MAX_DEPTH as u64) {
            chain.push(made(
                node(number),
                apply(Transform::Reverse, node(number - 1), &[]),
            ));
        }
        let nodes = Nodes::new(chain).unwrap();
        let deepest = node(MAX_DEPTH as u64);
        let past = node(MAX_DEPTH as u64 + 1);
        let adding = |body: Body| with(&nodes, made(past, body)).map(drop);
        assert_eq!(
            adding(apply(Transform::Reverse, deepest, &[])),
            Err(Refused::Mistyped(Mistyped::TooDeep))
        );
        assert_eq!(
            adding(apply(Transform::Stack, node(1), &[deepest])),
            Err(Refused::Mistyped(Mistyped::TooDeep))
        );
        assert_eq!(adding(apply(Transform::Stack, node(1), &[node(2)])), Ok(()));
    }

    #[test]
    fn a_variation_varies_notes_inside_their_period() {
        let variation = |base, step| Body::Variation {
            base,
            changes: vec![StepChange::rest(step)],
        };
        let nodes = with(&sources(), made(NEXT, variation(NOTES, 15))).unwrap();
        assert_eq!(nodes.resolve(NEXT), resolved(Kind::Notes, 16));
        let redefined =
            |body: Body| changed(&nodes, [on(NEXT, node::Edit::Redefine(body))]).map(drop);
        assert_eq!(
            redefined(variation(NOTES, 16)),
            Err(Refused::Mistyped(Mistyped::StepOutside {
                node: NEXT,
                step: 16
            }))
        );
        assert_eq!(
            redefined(variation(RHYTHM, 0)),
            Err(Refused::Mistyped(Mistyped::Lacks {
                node: NEXT,
                need: Need::Notes,
                kind: Kind::Rhythm
            }))
        );
    }

    #[test]
    fn a_node_stood_in_for_is_read_as_its_stand_in() {
        let other = node(6);
        let five = Body::Rhythm {
            steps: vec![true; 5],
        };
        let masked = made(NEXT, apply(Transform::Mask, NOTES, &[RHYTHM]));
        let nodes = changed(
            &sources(),
            [Edit::Add(masked), Edit::Add(made(other, five))],
        );
        let nodes = nodes.unwrap();
        let stood_in = |id| (id == RHYTHM).then_some(other);
        assert_eq!(
            nodes.resolve_where(NEXT, stood_in),
            resolved(Kind::Notes, 80)
        );
        assert_eq!(
            nodes.resolve_where(RHYTHM, stood_in),
            resolved(Kind::Rhythm, 5)
        );
        assert_eq!(nodes.resolve(NEXT), resolved(Kind::Notes, 48));
        let wrong = |id| (id == RHYTHM).then_some(SHARE);
        assert!(matches!(
            nodes.resolve_where(NEXT, wrong),
            Err(Mistyped::Side { .. })
        ));
        let round = |id| (id == RHYTHM).then_some(NEXT);
        assert_eq!(nodes.resolve_where(NEXT, round), Err(Mistyped::Cycle(NEXT)));
        assert_eq!(nodes.resolves_where(stood_in), Ok(()));
        assert!(nodes.resolves_where(wrong).is_err());
    }
}
