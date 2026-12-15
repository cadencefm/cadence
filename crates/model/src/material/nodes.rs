//! Every node of a song as one value: a graph in which each node has a kind and a
//! period, and nothing reads what is not there.
//!
//! [`Nodes`] is always whole. To change it, take a [`Draft`], change the draft, and
//! [`Draft::finish`] it: the only way back to `Nodes`.

use super::kind::{Kind, Need, Side};
use super::node::{self, Body, Node, NodeName};
use super::replacements::Chains;
use cadence_id::NodeId;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;

/// The most nodes a song holds.
pub const MAX_NODES: usize = 4096;

/// The most nodes between a node and the farthest source it is made from, itself
/// included, and the most stand-ins one chain of them holds.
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

/// The nodes of a graph or of a draft of one, to read. They are kept in one list in
/// the order of their identities, and nothing beside the list is kept in step with it:
/// a node is found by its identity with a binary search, in the logarithm of how many
/// there are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    nodes: Vec<Node>,
}

/// What is known of a node once it is resolved: what it yields, and how many nodes the
/// longest chain down from it holds, itself included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Known {
    resolved: Resolved,
    height: usize,
}

/// How far a walk has come with a node.
#[derive(Clone, Copy, Debug)]
enum Mark {
    /// Being resolved: met again before it is, it reads itself.
    Walking,
    Done(Known),
}

/// What a walk remembers of the nodes it comes to, by their places in the graph's list.
trait Memo {
    /// What is known of a node, or how far the walk has come with it.
    fn get(&self, at: usize) -> Option<Mark>;
    fn set(&mut self, at: usize, mark: Mark);
}

/// A walk that knows nothing beforehand and remembers only what it comes to.
impl Memo for HashMap<usize, Mark> {
    fn get(&self, at: usize) -> Option<Mark> {
        HashMap::get(self, &at).copied()
    }

    fn set(&mut self, at: usize, mark: Mark) {
        self.insert(at, mark);
    }
}

/// A walk of the whole graph, remembering each node in its place.
impl Memo for Vec<Option<Mark>> {
    fn get(&self, at: usize) -> Option<Mark> {
        self[at]
    }

    fn set(&mut self, at: usize, mark: Mark) {
        self[at] = Some(mark);
    }
}

/// A walk again of the nodes stamped `stamp` in `again`, which knows the rest already.
/// What it remembers carries the stamp, so the room it is kept in serves walk after walk.
struct Again<'r> {
    known: &'r [Known],
    again: &'r [u32],
    marks: &'r mut [(u32, Mark)],
    stamp: u32,
}

impl Memo for Again<'_> {
    fn get(&self, at: usize) -> Option<Mark> {
        if self.again[at] != self.stamp {
            return Some(Mark::Done(self.known[at]));
        }
        let (stamp, mark) = self.marks[at];
        (stamp == self.stamp).then_some(mark)
    }

    fn set(&mut self, at: usize, mark: Mark) {
        self.marks[at] = (self.stamp, mark);
    }
}

/// One walk of the graph. Each node is resolved once, with the height of what it is made
/// of, so a node shared by many chains is walked once and still held to the limit on the
/// longest. What `memo` knows already is not walked at all. Wherever a node is named,
/// `read` gives the node read in its place, which is the node itself where nothing
/// stands in for it; the walk asks once for each node named, and follows no chain.
struct Walk<'a, R, M> {
    nodes: &'a Graph,
    read: R,
    memo: M,
}

impl<R, M> Walk<'_, R, M>
where
    R: FnMut(NodeId) -> Result<NodeId, Mistyped>,
    M: Memo,
{
    /// What the node read wherever `id` is named resolves to, `depth` nodes below the
    /// one the walk started from.
    fn resolve(&mut self, id: NodeId, depth: usize) -> Result<Known, Mistyped> {
        let read = (self.read)(id)?;
        let at = self
            .nodes
            .position(read)
            .map_err(|_| Mistyped::Missing(read))?;
        match self.memo.get(at) {
            Some(Mark::Done(known)) => return Ok(known),
            Some(Mark::Walking) => return Err(Mistyped::Cycle(read)),
            None => {}
        }
        // A chain this deep below where the walk started is too deep for that node.
        if depth >= MAX_DEPTH {
            return Err(Mistyped::TooDeep);
        }
        self.memo.set(at, Mark::Walking);
        let known = self.define(at, depth)?;
        if known.height > MAX_DEPTH {
            return Err(Mistyped::TooDeep);
        }
        self.memo.set(at, Mark::Done(known));
        Ok(known)
    }

    /// One input of a node `depth` nodes below where the walk started, raising `height`
    /// to hold what the input is made of.
    fn input(
        &mut self,
        id: NodeId,
        depth: usize,
        height: &mut usize,
    ) -> Result<Resolved, Mistyped> {
        let known = self.resolve(id, depth + 1)?;
        *height = (*height).max(known.height + 1);
        Ok(known.resolved)
    }

    /// What the node at a place in the list yields, `depth` nodes below where the walk
    /// started.
    fn define(&mut self, at: usize, depth: usize) -> Result<Known, Mistyped> {
        let nodes = self.nodes;
        let node = &nodes.nodes[at];
        let id = node.id();
        let mut height = 1;
        let (kind, period, written, repeats) = match node.body() {
            Body::Notes {
                length_steps,
                written,
            } => (
                Kind::Notes,
                Body::turns(written).and_then(|turns| turns.checked_mul(u64::from(*length_steps))),
                Some(u64::from(*length_steps)),
                Body::certain(written),
            ),
            Body::Rhythm { steps } => (Kind::Rhythm, Some(steps.len() as u64), None, true),
            Body::Values { unit, period, .. } | Body::SeededValues { unit, period, .. } => {
                (Kind::Values(*unit), Some(u64::from(*period)), None, true)
            }
            Body::Euclidean { steps, .. } => (Kind::Rhythm, Some(u64::from(*steps)), None, true),
            Body::Variation { base, changes } => {
                let base = self.input(*base, depth, &mut height)?;
                if !base.kind.offers(Need::Notes) {
                    return Err(Mistyped::Lacks {
                        node: id,
                        need: Need::Notes,
                        kind: base.kind,
                    });
                }
                let last = changes.last_step();
                if let Some(step) = last.filter(|&last| u64::from(last) >= base.period) {
                    return Err(Mistyped::StepOutside { node: id, step });
                }
                let period = Body::turns(changes).and_then(|turns| turns.checked_mul(base.period));
                let repeats = base.repeats && Body::certain(changes);
                (Kind::Notes, period, None, repeats)
            }
            Body::Apply {
                transform,
                bypassed,
                main,
                sides,
            } => {
                let kind = transform.kind();
                let main = self.input(*main, depth, &mut height)?;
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
                    let side = self.input(side, depth, &mut height)?;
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
            Some(period) if period > 0 => Ok(Known {
                resolved: Resolved {
                    kind,
                    period,
                    length: written.unwrap_or(period),
                    repeats,
                },
                height,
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

    /// The nodes, in the order of their identities.
    pub fn iter(&self) -> impl Iterator<Item = &Node> + '_ {
        self.nodes.iter()
    }

    /// Where the node with an identity is in the list, or where it would go.
    fn position(&self, id: NodeId) -> Result<usize, usize> {
        self.nodes.binary_search_by_key(&id, Node::id)
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.position(id).ok().map(|at| &self.nodes[at])
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.position(id).is_ok()
    }

    /// The lowest identity no node has had the chance to take.
    pub fn next_id(&self) -> Option<NodeId> {
        NodeId::after(self.nodes.last().map(Node::id))
    }

    /// The nodes that read `id` directly.
    pub fn readers(&self, id: NodeId) -> impl Iterator<Item = &Node> + '_ {
        self.nodes
            .iter()
            .filter(move |node| node.body().inputs().any(|input| input == id))
    }

    /// What a node yields and how it comes round.
    pub fn resolve(&self, id: NodeId) -> Result<Resolved, Mistyped> {
        let mut walk = self.walk(Ok, HashMap::new());
        walk.resolve(id, 0).map(|known| known.resolved)
    }

    /// The same where some nodes are stood in for by others a pair at a time: wherever a
    /// node is named, what `replaced` gives for it is read in its place, and what it gives
    /// for that in turn, no more than [`MAX_DEPTH`] times over. Each chain is followed
    /// once in the walk, as [`Replacements`](super::replacements::Replacements) follows it.
    pub fn resolve_where(
        &self,
        id: NodeId,
        replaced: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<Resolved, Mistyped> {
        let mut chains = Chains::new(replaced);
        let mut walk = self.walk(|id| chains.end(id), HashMap::new());
        walk.resolve(id, 0).map(|known| known.resolved)
    }

    fn walk<R, M>(&self, read: R, memo: M) -> Walk<'_, R, M> {
        Walk {
            nodes: self,
            read,
            memo,
        }
    }

    /// Every node resolved in one walk of the graph, or the first thing that keeps one
    /// from resolving.
    pub(crate) fn resolutions(&self) -> Result<Resolutions<'_>, Mistyped> {
        let mut walk = self.walk(Ok, vec![None; self.nodes.len()]);
        let known = self.nodes.iter().map(|node| walk.resolve(node.id(), 0));
        let known = known.collect::<Result<Vec<_>, _>>()?;
        let mut readers = vec![Vec::new(); self.nodes.len()];
        for (at, node) in self.nodes.iter().enumerate() {
            for input in node.body().inputs() {
                if let Ok(read) = self.position(input) {
                    readers[read].push(at);
                }
            }
        }
        Ok(Resolutions {
            graph: self,
            known,
            readers,
        })
    }

    /// The first thing that keeps these nodes from being a graph.
    fn broken(&self) -> Option<Refused> {
        if self.nodes.len() > MAX_NODES {
            return Some(Refused::Full);
        }
        let twice = self
            .nodes
            .windows(2)
            .find(|pair| pair[0].id() == pair[1].id());
        if let Some(pair) = twice {
            return Some(Refused::Twice(pair[0].id()));
        }
        let mut names = HashSet::new();
        for node in &self.nodes {
            if let Some(name) = node.name().filter(|name| !names.insert(name.as_str())) {
                return Some(Refused::NameTaken(name.clone()));
            }
        }
        for node in &self.nodes {
            if let Some(gone) = node.body().inputs().find(|input| !self.contains(*input)) {
                return Some(Refused::Read {
                    node: gone,
                    by: node.id(),
                });
            }
        }
        self.resolutions().err().map(Refused::Mistyped)
    }
}

/// Every node of a graph resolved once, to be read again by identity, and to resolve
/// again only what changes where some nodes are stood in for by others.
pub(crate) struct Resolutions<'a> {
    graph: &'a Graph,
    /// What is known of each node, at its place in the graph's list.
    known: Vec<Known>,
    /// The places of the nodes that read each node, at its place in the list.
    readers: Vec<Vec<usize>>,
}

/// Room to walk some nodes of a graph again, kept from one walk to the next: each node
/// walked again is stamped with the walk, and what the walk comes to know of it is kept
/// beside the stamp.
pub(crate) struct Room {
    again: Vec<u32>,
    marks: Vec<(u32, Mark)>,
    stamp: u32,
}

impl Resolutions<'_> {
    /// Room to walk the graph's nodes again in.
    pub(crate) fn room(&self) -> Room {
        Room {
            again: vec![0; self.known.len()],
            marks: vec![(0, Mark::Walking); self.known.len()],
            stamp: 0,
        }
    }

    /// What a node yields and how it comes round, when it is in the graph.
    pub(crate) fn get(&self, id: NodeId) -> Option<Resolved> {
        let at = self.graph.position(id).ok()?;
        Some(self.known[at].resolved)
    }

    /// Whether every node still resolves where `read` gives the node read in place of
    /// each of those in `stood_in`, as
    /// [`Replacements::get`](super::replacements::Replacements::get) gives it. Only the nodes that
    /// read one of those, at any remove, can resolve otherwise, so only they are walked
    /// again, each asking `read` once for each of its inputs; what lies below them is
    /// known already and is not walked. The check costs the nodes stood in for and the
    /// nodes that read them, each with its inputs, not the graph.
    pub(crate) fn stood_in(
        &self,
        room: &mut Room,
        stood_in: impl IntoIterator<Item = NodeId>,
        read: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<(), Mistyped> {
        let graph = self.graph;
        room.stamp += 1;
        let stamp = room.stamp;
        let mut walked = Vec::new();
        let mut pending: Vec<usize> = stood_in
            .into_iter()
            .filter_map(|id| graph.position(id).ok())
            .collect();
        while let Some(at) = pending.pop() {
            if room.again[at] != stamp {
                room.again[at] = stamp;
                walked.push(at);
                pending.extend(&self.readers[at]);
            }
        }
        walked.sort_unstable();
        let memo = Again {
            known: &self.known,
            again: &room.again,
            marks: &mut room.marks,
            stamp,
        };
        let mut walk = graph.walk(|id| Ok(read(id).unwrap_or(id)), memo);
        walked
            .into_iter()
            .try_for_each(|at| walk.resolve(graph.nodes[at].id(), 0).map(drop))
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
    /// These nodes as a graph, in any order, when no two share an identity or a name and
    /// every one resolves.
    pub fn new(mut nodes: Vec<Node>) -> Result<Self, Refused> {
        nodes.sort_by_key(Node::id);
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
        self.check()?;
        Ok(Nodes(self.0))
    }

    /// Whether this draft is a graph as it stands.
    pub fn check(&self) -> Result<(), Refused> {
        match self.0.broken() {
            Some(refused) => Err(refused),
            None => Ok(()),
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
                let at = self.position(id).err().ok_or(Refused::Twice(id))?;
                // The stage is not among them yet, so it goes on reading its input.
                let readers = self.0.nodes.iter_mut();
                readers.for_each(|held| held.read_instead(after, id));
                self.0.nodes.insert(at, stage);
                Ok(())
            }
            Edit::Fork { of, id, name } => {
                let copy = self.get(of).ok_or(Refused::Absent(of))?.copy_as(id, name);
                self.add(copy)
            }
            Edit::Remove(id) => self.take(id).map(drop),
            Edit::Node { node, edit } => {
                let at = self.position(node).map_err(|_| Refused::Absent(node))?;
                let held = &mut self.0.nodes[at];
                held.apply(edit).map_err(|why| Refused::Node { node, why })
            }
        }
    }

    fn add(&mut self, node: Node) -> Result<(), Refused> {
        let id = node.id();
        let at = self.position(id).err().ok_or(Refused::Twice(id))?;
        self.0.nodes.insert(at, node);
        Ok(())
    }

    fn take(&mut self, id: NodeId) -> Result<Node, Refused> {
        let at = self.position(id).map_err(|_| Refused::Absent(id))?;
        Ok(self.0.nodes.remove(at))
    }

    /// Takes away every node with no name that nothing reads: no node here, and
    /// nothing `outside` the graph. What that leaves unread goes too. Gives the
    /// identities of those taken, in order. Each node is looked at once for each node
    /// that reads it.
    pub(crate) fn drop_unread(&mut self, outside: &HashSet<NodeId>) -> Vec<NodeId> {
        let graph = &self.0;
        let mut readers = vec![0_usize; graph.nodes.len()];
        let inputs = |at: usize| {
            let inputs = graph.nodes[at].body().inputs();
            inputs.filter_map(|input| graph.position(input).ok())
        };
        for at in 0..graph.nodes.len() {
            inputs(at).for_each(|read| readers[read] += 1);
        }
        let loose = |at: usize, readers: &[usize]| {
            let node = &graph.nodes[at];
            readers[at] == 0 && node.name().is_none() && !outside.contains(&node.id())
        };
        let mut pending: Vec<usize> = (0..graph.nodes.len())
            .filter(|&at| loose(at, &readers))
            .collect();
        let mut dropped = vec![false; graph.nodes.len()];
        while let Some(at) = pending.pop() {
            if std::mem::replace(&mut dropped[at], true) {
                continue;
            }
            for read in inputs(at) {
                readers[read] -= 1;
                if loose(read, &readers) {
                    pending.push(read);
                }
            }
        }
        let held = std::mem::take(&mut self.0.nodes).into_iter().zip(dropped);
        let (gone, kept): (Vec<_>, Vec<_>) = held.partition(|(_, gone)| *gone);
        self.0.nodes = kept.into_iter().map(|(node, _)| node).collect();
        gone.into_iter().map(|(node, _)| node.id()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::kind::ValueUnit;
    use super::super::transform::{ArpMode, NodeParam, Transform};
    use super::*;
    use cadence_id::id;
    use cadence_music::curve::{Point, ValueMode};
    use cadence_music::note::{Note, NoteGate, Probability, StepCondition, Velocity, Written};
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
            written: [(0, Note::degree(0))].into_iter().collect(),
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

        let third_time = Note {
            condition: StepCondition::new(1, 3).unwrap(),
            ..Note::degree(0)
        };
        let conditional = Body::Notes {
            length_steps: 16,
            written: [(0, third_time)].into_iter().collect(),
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

        let maybe = Note {
            probability: Probability::new(0.5).unwrap(),
            ..Note::degree(0)
        };
        let maybe: Written = [(0, maybe)].into_iter().collect();
        let unsure = Body::Notes {
            length_steps: 4,
            written: maybe.clone(),
        };
        let nodes = with(&sources(), made(NEXT, unsure)).unwrap();
        assert_eq!(repeats(&nodes, NEXT), Ok(false));
        let varied = Body::Variation {
            base: NOTES,
            changes: maybe,
        };
        let nodes = with(&sources(), made(NEXT, varied)).unwrap();
        assert_eq!(repeats(&nodes, NEXT), Ok(false));
        assert_eq!(repeats(&nodes, NOTES), Ok(true));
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
            changes: Written::new(),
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
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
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
            changes: [(step, &[][..])].into_iter().collect(),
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
        let resolutions = nodes.resolutions().unwrap();
        let mut room = resolutions.room();
        assert_eq!(resolutions.stood_in(&mut room, [RHYTHM], stood_in), Ok(()));
        assert!(resolutions.stood_in(&mut room, [RHYTHM], wrong).is_err());
        assert_eq!(resolutions.stood_in(&mut room, [RHYTHM], stood_in), Ok(()));
        // Nodes that stand in for one another are read through to the last.
        let third = node(7);
        let nodes = with(
            &nodes,
            made(
                third,
                Body::Rhythm {
                    steps: vec![true; 7],
                },
            ),
        )
        .unwrap();
        let chain = |id| match id {
            id if id == RHYTHM => Some(other),
            id if id == other => Some(third),
            _ => None,
        };
        assert_eq!(nodes.resolve_where(NEXT, chain), resolved(Kind::Notes, 112));
        let round = |id| match id {
            id if id == RHYTHM => Some(other),
            id if id == other => Some(RHYTHM),
            _ => None,
        };
        assert_eq!(
            nodes.resolve_where(NEXT, round),
            Err(Mistyped::Cycle(RHYTHM))
        );
    }

    #[test]
    fn a_node_is_found_by_its_identity_whatever_order_they_are_given_in() {
        let given = [SHARE, NOTES, DEGREES, RHYTHM];
        let made_each = |id| match id {
            id if id == NOTES => made(id, notes(16)),
            id => made(id, curve(ValueUnit::Normalized, 4)),
        };
        let nodes = Nodes::new(given.map(made_each).to_vec()).unwrap();
        let held: Vec<_> = nodes.iter().map(Node::id).collect();
        assert_eq!(held, [NOTES, RHYTHM, DEGREES, SHARE]);
        assert!(given
            .iter()
            .all(|id| nodes.get(*id).map(Node::id) == Some(*id)));
        assert_eq!(nodes.get(NEXT), None);
        assert_eq!(nodes.next_id(), Some(NEXT));

        // What a draft adds, forks or puts in as a stage is found the same way.
        let stage = made(node(9), apply(Transform::Reverse, NOTES, &[]));
        let fork = Edit::Fork {
            of: SHARE,
            id: node(6),
            name: None,
        };
        let edits = [Edit::InsertStage(stage), fork, Edit::Remove(DEGREES)];
        let changed = changed(&nodes, edits).unwrap();
        let held: Vec<_> = changed.iter().map(Node::id).collect();
        assert_eq!(held, [NOTES, RHYTHM, SHARE, node(6), node(9)]);
        assert!(held
            .iter()
            .all(|id| changed.get(*id).map(Node::id) == Some(*id)));
    }

    /// A ladder of stages, each reading the one before it and the first, over a chain
    /// that the first is made of.
    fn ladder(rungs: u64, chain: u64) -> Nodes {
        let mut held = vec![made(node(1), notes(16))];
        for number in 2..=chain {
            held.push(made(
                node(number),
                apply(Transform::Reverse, node(number - 1), &[]),
            ));
        }
        let first = node(chain);
        for number in chain + 1..=chain + rungs {
            let read = [node(number - 1), first];
            held.push(made(
                node(number),
                apply(Transform::Stack, read[0], &read[1..]),
            ));
        }
        Nodes::new(held).unwrap()
    }

    #[test]
    fn a_node_read_by_many_chains_is_resolved_once() {
        // Each input of each node is read once however many chains reach it, at however
        // many depths: walked again from the bottom of the ladder, each node above it is
        // asked for once as itself and once for each input, and nothing below it is.
        for (rungs, chain) in [(4, 1), (20, 10)] {
            let nodes = ladder(rungs, chain);
            let resolutions = nodes.resolutions().unwrap();
            let read = std::cell::Cell::new(0);
            let counted = |_| {
                read.set(read.get() + 1);
                None
            };
            let mut room = resolutions.room();
            let bottom = node(chain);
            assert_eq!(resolutions.stood_in(&mut room, [bottom], counted), Ok(()));
            let walked = rungs as usize + 1;
            let inputs = 2 * rungs as usize + usize::from(chain > 1);
            assert_eq!(read.get(), walked + inputs);

            // Stood in for a pair at a time, each node is asked for once.
            read.set(0);
            let top = node(chain + rungs);
            assert!(nodes.resolve_where(top, counted).is_ok());
            assert_eq!(read.get(), nodes.len());
        }
    }

    #[test]
    fn a_stand_in_is_checked_against_only_what_reads_what_it_stands_in_for() {
        // However many nodes the graph holds, standing one in walks the nodes that read
        // it and no others.
        let walked = |more: u64| {
            let mut held = vec![
                made(NOTES, notes(16)),
                made(
                    RHYTHM,
                    Body::Rhythm {
                        steps: vec![true; 3],
                    },
                ),
                made(NEXT, apply(Transform::Mask, NOTES, &[RHYTHM])),
            ];
            let other = node(6);
            held.push(made(
                other,
                Body::Rhythm {
                    steps: vec![true; 5],
                },
            ));
            for number in 0..more {
                let id = node(100 + number);
                held.push(made(id, apply(Transform::Reverse, NOTES, &[])));
            }
            let nodes = Nodes::new(held).unwrap();
            let resolutions = nodes.resolutions().unwrap();
            let read = std::cell::Cell::new(0);
            let stood_in = |id| {
                read.set(read.get() + 1);
                (id == RHYTHM).then_some(other)
            };
            let mut room = resolutions.room();
            assert_eq!(resolutions.stood_in(&mut room, [RHYTHM], stood_in), Ok(()));
            read.get()
        };
        assert_eq!(walked(10), walked(1_000));
    }
}
