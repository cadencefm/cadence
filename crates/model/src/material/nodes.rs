//! Every node of a song as one value: a graph in which each node has a kind and a
//! period, and nothing reads what is not there.
//!
//! [`Nodes`] is always whole. To change it, take a [`Draft`], change the draft, and
//! [`Draft::finish`] it: the only way back to `Nodes`.

use super::kind::{Kind, Need, Side};
use super::node::{self, Body, Node, NodeName};
use super::replacements::{Chains, Replacements};
use cadence_id::NodeId;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;

/// The most nodes a song holds.
pub const MAX_NODES: usize = 4096;

/// The most nodes between a node and the farthest source it is made from, itself
/// included.
pub const MAX_DEPTH: usize = 32;

/// The most stand-ins one chain of them holds: a node stood in for by one that is stood
/// in for in turn, and so on.
pub const MAX_CHAIN: usize = 32;

/// What a node yields and how it comes round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// A chain of stand-ins longer than [`MAX_CHAIN`].
    LongChain,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// Why a walk with this memory stops short of an answer.
    type Halt: From<Mistyped>;

    /// What is known of a node, or how far the walk has come with it.
    fn get(&self, at: usize) -> Option<Mark>;
    fn set(&mut self, at: usize, mark: Mark);

    /// Lets the walk work out what the node at `at` yields, or stops it.
    fn define(&mut self, _at: usize) -> Result<(), Self::Halt> {
        Ok(())
    }
}

/// A walk that knows nothing beforehand and remembers only what it comes to.
impl Memo for HashMap<usize, Mark> {
    type Halt = Mistyped;

    fn get(&self, at: usize) -> Option<Mark> {
        HashMap::get(self, &at).copied()
    }

    fn set(&mut self, at: usize, mark: Mark) {
        self.insert(at, mark);
    }
}

/// A walk of the whole graph, remembering each node in its place.
impl Memo for Vec<Option<Mark>> {
    type Halt = Mistyped;

    fn get(&self, at: usize) -> Option<Mark> {
        self[at]
    }

    fn set(&mut self, at: usize, mark: Mark) {
        self[at] = Some(mark);
    }
}

/// A walk of what one section or instance reads otherwise than the song does, which
/// knows what the song reads already. What it comes to is kept in `room`, stamped with
/// the walk. A node built from nothing that any section or instance stands in for reads
/// as the song reads it; below a stand-in, any other is walked, and above what is stood
/// in for, only what the walk has come to reads otherwise. Each node walked below a
/// stand-in is spent from `readings` before it is resolved.
struct Placed<'r> {
    known: &'r [Known],
    room: &'r mut Room,
    readings: &'r mut Readings,
    /// Whether a node not yet come to is walked, where it may be built from what is
    /// stood in for, or read as the song reads it.
    below: bool,
}

impl Memo for Placed<'_> {
    type Halt = Halt;

    fn get(&self, at: usize) -> Option<Mark> {
        let (stamp, mark) = self.room.marks[at];
        if stamp == self.room.stamp {
            return Some(mark);
        }
        if self.below && self.room.touched[at] {
            return None;
        }
        Some(Mark::Done(self.known[at]))
    }

    fn set(&mut self, at: usize, mark: Mark) {
        self.room.marks[at] = (self.room.stamp, mark);
    }

    fn define(&mut self, _at: usize) -> Result<(), Halt> {
        Ok(self.readings.spend(Reading::Node, 1)?)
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
    fn resolve(&mut self, id: NodeId, depth: usize) -> Result<Known, M::Halt> {
        let read = (self.read)(id)?;
        let at = self
            .nodes
            .position(read)
            .map_err(|_| Mistyped::Missing(read))?;
        match self.memo.get(at) {
            Some(Mark::Done(known)) => return Ok(known),
            Some(Mark::Walking) => return Err(Mistyped::Cycle(read).into()),
            None => {}
        }
        // A chain this deep below where the walk started is too deep for that node.
        if depth >= MAX_DEPTH {
            return Err(Mistyped::TooDeep.into());
        }
        self.memo.define(at)?;
        self.memo.set(at, Mark::Walking);
        let known = self.define(at, depth)?;
        if known.height > MAX_DEPTH {
            return Err(Mistyped::TooDeep.into());
        }
        self.memo.set(at, Mark::Done(known));
        Ok(known)
    }

    /// One input of a node `depth` nodes below where the walk started, raising `height`
    /// to hold what the input is made of.
    fn input(&mut self, id: NodeId, depth: usize, height: &mut usize) -> Result<Resolved, M::Halt> {
        let known = self.resolve(id, depth + 1)?;
        *height = (*height).max(known.height + 1);
        Ok(known.resolved)
    }

    /// What the node at a place in the list yields, `depth` nodes below where the walk
    /// started. It looks at what the node reads, as many as
    /// [`MAX_COMBINE_INPUTS`](super::transform::MAX_COMBINE_INPUTS), and at what the node
    /// holds of itself, never at each of its notes, hits or points.
    fn define(&mut self, at: usize, depth: usize) -> Result<Known, M::Halt> {
        let nodes = self.nodes;
        let node = &nodes.nodes[at];
        let id = node.id();
        let mut height = 1;
        let (kind, period, written, repeats) = match node.body() {
            Body::Notes { length_steps, .. } => (
                Kind::Notes,
                node.turns()
                    .and_then(|turns| turns.checked_mul(u64::from(*length_steps))),
                Some(u64::from(*length_steps)),
                node.certain(),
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
                    }
                    .into());
                }
                let last = changes.last_step();
                if let Some(step) = last.filter(|&last| u64::from(last) >= base.period) {
                    return Err(Mistyped::StepOutside { node: id, step }.into());
                }
                let period = node
                    .turns()
                    .and_then(|turns| turns.checked_mul(base.period));
                let repeats = base.repeats && node.certain();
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
                    }
                    .into());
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
                        }
                        .into());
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
            _ => Err(Mistyped::TooLong(id).into()),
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

    /// Where the node with an identity is in the list, when it is there.
    pub(crate) fn place(&self, id: NodeId) -> Option<usize> {
        self.position(id).ok()
    }

    /// The node at a place in the list, when there is one there.
    pub(crate) fn at(&self, place: usize) -> Option<&Node> {
        self.nodes.get(place)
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
    /// for that in turn, no more than [`MAX_CHAIN`] times over. Each chain is followed
    /// once in the walk.
    pub fn resolve_where(
        &self,
        id: NodeId,
        replaced: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<Resolved, Mistyped> {
        let mut chains = Chains::new(|node| Ok::<_, Mistyped>(replaced(node)));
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

/// Why reading the nodes where a section or an instance stands some in for others
/// stopped short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// A node that does not resolve there.
    Mistyped(Mistyped),
    /// More node readings than a song's sections and instances may change between
    /// them.
    Spent,
}

impl From<Mistyped> for Halt {
    fn from(mistyped: Mistyped) -> Self {
        Self::Mistyped(mistyped)
    }
}

/// More node readings than a song's sections and instances may change between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spent;

impl From<Spent> for Halt {
    fn from(Spent: Spent) -> Self {
        Self::Spent
    }
}

/// What one reading is: a piece of the work of checking a song's sections and
/// instances, each no larger however large the song is. Finding a node or a stand-in by
/// its identity is a binary search among them, and costs their logarithm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// A stand-in a section or an instance holds, looked at, followed, compared, kept or
    /// looked through once.
    StandIn,
    /// A node come to in a walk up from what some section or instance stands in for,
    /// marking what may read otherwise anywhere.
    Marked,
    /// A node resolved below a stand-in, or taken up again above what is stood in for,
    /// where a section or an instance may read it otherwise than the song does: what it
    /// reads, as many as [`MAX_COMBINE_INPUTS`](super::transform::MAX_COMBINE_INPUTS),
    /// looked up, and what it holds of itself looked at, never each of its notes, hits
    /// or points.
    Node,
    /// A node followed, and looked round, for a modulation that may come round where a
    /// section or an instance stands something in: what it reads, and the curve of each
    /// modulation that moves it, looked at.
    Followed,
}

/// The readings checking a song's sections and instances does, against the most there
/// may be. Every piece of that work is a reading, spent here before it is done, so the
/// check does no more than the most there may be, and stops where it would.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Readings {
    most: usize,
    spent: usize,
    /// Of those spent, how many of each kind.
    of: [usize; 4],
}

impl Readings {
    pub(crate) fn new(most: usize) -> Self {
        Self {
            most,
            spent: 0,
            of: [0; 4],
        }
    }

    /// How many have been spent.
    #[cfg(test)]
    pub(crate) fn spent(&self) -> usize {
        self.spent
    }

    /// How many of one kind have been spent.
    #[cfg(test)]
    pub(crate) fn of(&self, reading: Reading) -> usize {
        self.of[reading as usize]
    }

    /// Spends `count` readings of one kind, before they are done; or stops, spending
    /// none of them, where they would be more than there may be.
    pub(crate) fn spend(&mut self, reading: Reading, count: usize) -> Result<(), Spent> {
        let spent = self.spent.checked_add(count);
        self.spent = spent.filter(|spent| *spent <= self.most).ok_or(Spent)?;
        self.of[reading as usize] += count;
        Ok(())
    }
}

/// Room to read the graph in, section after section, where each stands some nodes in for
/// others. What a walk comes to is stamped with the walk, so the room serves walk after
/// walk without being cleared.
pub(crate) struct Room {
    /// Whether each node is built, at any remove, from one that some section or
    /// instance stands in for: only such a node can read otherwise anywhere.
    touched: Vec<bool>,
    marks: Vec<(u32, Mark)>,
    /// The walk each node was last queued in, to be resolved again above what is stood
    /// in for.
    queued: Vec<u32>,
    stamp: u32,
    /// Each set of changes already followed up from what is stood in for: what each
    /// node stood in for that anything reads is read as, where that is otherwise than
    /// it, and each other node stood in for that a change could come up to, which is
    /// not read there.
    changes: HashSet<Vec<(NodeId, Option<Known>)>>,
}

impl Resolutions<'_> {
    /// What a node yields and how it comes round, when it is in the graph.
    pub(crate) fn get(&self, id: NodeId) -> Option<Resolved> {
        let at = self.graph.position(id).ok()?;
        Some(self.known[at].resolved)
    }

    /// Room to read the graph in, with nothing in it marked as stood in for yet.
    pub(crate) fn room(&self) -> Room {
        let count = self.known.len();
        Room {
            touched: vec![false; count],
            marks: vec![(0, Mark::Walking); count],
            queued: vec![0; count],
            stamp: 0,
            changes: HashSet::new(),
        }
    }

    /// Marks in `room` each of `stood_in`, which some section or instance stands in for,
    /// and every node built from one, in a walk up from them that comes to no node it
    /// has marked already. Each node come to is spent from `readings` first.
    pub(crate) fn touch(
        &self,
        room: &mut Room,
        stood_in: impl IntoIterator<Item = NodeId>,
        readings: &mut Readings,
    ) -> Result<(), Spent> {
        let places = stood_in.into_iter().filter_map(|id| self.graph.place(id));
        let mut pending: Vec<usize> = places.collect();
        while let Some(at) = pending.pop() {
            readings.spend(Reading::Marked, 1)?;
            if !std::mem::replace(&mut room.touched[at], true) {
                pending.extend(&self.readers[at]);
            }
        }
        Ok(())
    }

    /// Whether every node read where `replacements` gives what is read in place of some
    /// still resolves, reading no more than it must. Below each node read in place of
    /// another, the nodes it is built from are walked as they are read there, as far as
    /// anything stood in for anywhere lies beneath them, so that a chain too deep or one
    /// that comes back to itself is found. Above each node stood in for, a node that
    /// reads it is resolved again only while what it reads comes out otherwise than in
    /// the song, or taller: one read in place of another of the same kind, length and
    /// period, and no taller, changes nothing above it. A node stood in for is read
    /// nowhere there, and is not resolved there at all. A set of changes followed up
    /// already, for another section or instance that leaves the same nodes unread where
    /// a change could come up to them, is not followed again. Each stand-in looked
    /// through, each change kept, each node resolved below a stand-in and each taken up
    /// above what is stood in for is spent from `readings` before it is, and the walk
    /// stops where they would be too many.
    pub(crate) fn stood_in(
        &self,
        room: &mut Room,
        replacements: &Replacements,
        readings: &mut Readings,
    ) -> Result<(), Halt> {
        let graph = self.graph;
        readings.spend(Reading::StandIn, replacements.len())?;
        room.stamp += 1;
        let stamp = room.stamp;
        let read = |id| Ok(replacements.get(id).unwrap_or(id));
        let memo = Placed {
            known: &self.known,
            room,
            readings,
            below: true,
        };
        let mut walk = graph.walk(read, memo);
        let mut changes = Vec::new();
        let mut changed = Vec::new();
        for (node, end) in replacements.iter() {
            let at = graph.place(node).ok_or(Mistyped::Missing(node))?;
            let read = walk.resolve(end, 0)?;
            if self.otherwise(at, read) && !self.readers[at].is_empty() {
                changes.push((node, Some(read)));
                changed.push(at);
            } else if self.reads_touched(walk.memo.room, at) {
                changes.push((node, None));
            }
        }
        if changed.is_empty() {
            return Ok(());
        }
        walk.memo.readings.spend(Reading::StandIn, changes.len())?;
        if !walk.memo.room.changes.insert(changes) {
            return Ok(());
        }

        // Above what is stood in for, in the order of how tall each node is in the song,
        // so that what a node reads is known before it is resolved.
        walk.memo.below = false;
        let mut queue = vec![Vec::new(); MAX_DEPTH + 1];
        for at in changed {
            self.enqueue_readers(walk.memo.room, &mut queue, at);
        }
        for height in 0..=MAX_DEPTH {
            while let Some(at) = queue[height].pop() {
                walk.memo.readings.spend(Reading::Node, 1)?;
                let id = graph.nodes[at].id();
                if replacements.get(id).is_some() {
                    continue;
                }
                let (walked, mark) = walk.memo.room.marks[at];
                let read = match mark {
                    Mark::Done(read) if walked == stamp => read,
                    _ => {
                        let read = walk.define(at, 0)?;
                        if read.height > MAX_DEPTH {
                            return Err(Mistyped::TooDeep.into());
                        }
                        walk.memo.set(at, Mark::Done(read));
                        read
                    }
                };
                if self.otherwise(at, read) {
                    self.enqueue_readers(walk.memo.room, &mut queue, at);
                }
            }
        }
        Ok(())
    }

    /// Whether the node at `at` reads one that is stood in for anywhere, or built from
    /// one: whether a change could come up to it.
    fn reads_touched(&self, room: &Room, at: usize) -> bool {
        let inputs = self.graph.nodes[at].body().inputs();
        let mut places = inputs.filter_map(|input| self.graph.place(input));
        places.any(|input| room.touched[input])
    }

    /// Queues each node that reads the one at `at` to be resolved again in this walk, by
    /// how tall it is in the song, once.
    fn enqueue_readers(&self, room: &mut Room, queue: &mut [Vec<usize>], at: usize) {
        for &reader in &self.readers[at] {
            if room.queued[reader] != room.stamp {
                room.queued[reader] = room.stamp;
                queue[self.known[reader].height].push(reader);
            }
        }
    }

    /// Whether what is read at `at` comes out otherwise than the song reads it there, or
    /// taller.
    fn otherwise(&self, at: usize, read: Known) -> bool {
        let song = self.known[at];
        read.resolved != song.resolved || read.height > song.height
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
    pub(crate) fn check(&self) -> Result<(), Refused> {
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

    /// Takes away the nodes at the places in the list that `gone` marks, and gives their
    /// identities in order.
    pub(crate) fn take_marked(&mut self, gone: &[bool]) -> Vec<NodeId> {
        let held = std::mem::take(&mut self.0.nodes).into_iter().zip(gone);
        let (taken, kept): (Vec<_>, Vec<_>) = held.partition(|(_, gone)| **gone);
        self.0.nodes = kept.into_iter().map(|(node, _)| node).collect();
        taken.into_iter().map(|(node, _)| node.id()).collect()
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
    fn a_variation_comes_round_once_what_it_writes_has_had_all_its_turns() {
        // A variation of a phrase of sixteen steps comes round with the phrase, unless
        // what it writes sounds only on some turns: a note on the first of every three
        // takes three times round, and another on every four, twelve.
        let on = |turn, every| Note {
            condition: StepCondition::new(turn, every).unwrap(),
            ..Note::degree(0)
        };
        let varied = |changes: &[(u32, Note)]| {
            let changes = changes.iter().copied().collect();
            let variation = Body::Variation {
                base: NOTES,
                changes,
            };
            let nodes = with(&sources(), made(NEXT, variation)).unwrap();
            nodes.resolve(NEXT)
        };
        assert_eq!(varied(&[(2, Note::degree(1))]), resolved(Kind::Notes, 16));
        assert_eq!(varied(&[(2, on(1, 3))]), resolved(Kind::Notes, 48));
        let both = [(2, on(1, 3)), (5, on(2, 4))];
        assert_eq!(varied(&both), resolved(Kind::Notes, 192));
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
        // A chain holds as many as 32 nodes, its source included.
        let mut chain = vec![made(node(1), notes(16))];
        for number in 2..=32 {
            chain.push(made(
                node(number),
                apply(Transform::Reverse, node(number - 1), &[]),
            ));
        }
        let nodes = Nodes::new(chain).unwrap();
        let deepest = node(32);
        let past = node(33);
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
    fn a_loop_longer_than_the_deepest_chain_is_too_deep_before_it_comes_round() {
        // Each node of a loop reads the one before it, and the first reads the last.
        let looped = |length: u64| {
            let nodes = (1..=length).map(|number| {
                let before = if number == 1 { length } else { number - 1 };
                made(node(number), apply(Transform::Reverse, node(before), &[]))
            });
            Nodes::new(nodes.collect())
        };
        assert!(matches!(
            looped(32),
            Err(Refused::Mistyped(Mistyped::Cycle(_)))
        ));
        assert_eq!(looped(33), Err(Refused::Mistyped(Mistyped::TooDeep)));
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
        assert_eq!(read_where(&nodes, &[(RHYTHM, other)]).0, Ok(()));
        let side = read_where(&nodes, &[(RHYTHM, SHARE)]).0;
        assert!(matches!(side, Err(Halt::Mistyped(Mistyped::Side { .. }))));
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

    /// Whether every node resolves where `pairs` stand some in for others, as a section's
    /// check reads them, with how many nodes it resolves to say so.
    fn read_where(nodes: &Nodes, pairs: &[(NodeId, NodeId)]) -> (Result<(), Halt>, usize) {
        read_in_turn(nodes, &[pairs]).remove(0)
    }

    /// Whether every node resolves where each of `places` stands some in for others, as
    /// sections are checked one after another, with how many nodes each resolves.
    fn read_in_turn(
        nodes: &Nodes,
        places: &[&[(NodeId, NodeId)]],
    ) -> Vec<(Result<(), Halt>, usize)> {
        let mut readings = Readings::new(usize::MAX);
        let mut replacements = |pairs: &[(NodeId, NodeId)]| {
            let stand_in = |node| pairs.iter().find(|(of, _)| *of == node).map(|(_, by)| *by);
            let stood_in = pairs.iter().map(|(of, _)| *of);
            Replacements::follow(stood_in, stand_in, &mut readings).unwrap()
        };
        let replacements: Vec<_> = places.iter().map(|pairs| replacements(pairs)).collect();
        let resolutions = nodes.resolutions().unwrap();
        let mut room = resolutions.room();
        let stood_in = replacements.iter().flat_map(Replacements::nodes);
        resolutions
            .touch(&mut room, stood_in, &mut readings)
            .unwrap();
        let mut read = Vec::new();
        for replacements in &replacements {
            let before = readings.of(Reading::Node);
            let whole = resolutions.stood_in(&mut room, replacements, &mut readings);
            read.push((whole, readings.of(Reading::Node) - before));
        }
        read
    }

    #[test]
    fn a_place_is_checked_where_it_reads_a_node_that_another_changing_alike_does_not() {
        // A column as tall as a node may be over notes, and a taller stand-in for those:
        // where the top of the column is read, it is too tall. One place also stands a
        // phrase in for the top, so that the top is not read there, and the place after
        // it, changing what is under the column alike, is checked all the same.
        let mut held = vec![made(node(1), notes(16))];
        for number in 2..=32 {
            held.push(made(
                node(number),
                apply(Transform::Reverse, node(number - 1), &[]),
            ));
        }
        let top = node(32);
        let (under, taller, phrase) = (node(100), node(101), node(102));
        held.push(made(under, notes(16)));
        held.push(made(taller, apply(Transform::Reverse, under, &[])));
        held.push(made(phrase, notes(16)));
        let nodes = Nodes::new(held).unwrap();
        let first: &[_] = &[(node(1), taller), (top, phrase)];
        let second: &[_] = &[(node(1), taller)];
        let read = read_in_turn(&nodes, &[first, second]);
        let read: Vec<_> = read.into_iter().map(|(whole, _)| whole).collect();
        assert_eq!(read, [Ok(()), Err(Halt::Mistyped(Mistyped::TooDeep))]);
    }

    #[test]
    fn a_node_read_by_many_chains_is_resolved_once() {
        // Each node that reads what is stood in for, at any remove, is resolved once
        // however many chains reach it: stood in for by notes of another length, the top
        // of the column every stage reads changes every stage, and nothing below it.
        let shorter = node(9_999);
        for (rungs, chain) in [(4, 1), (20, 10)] {
            let mut held: Vec<Node> = ladder(rungs, chain).iter().cloned().collect();
            held.push(made(shorter, notes(8)));
            let nodes = Nodes::new(held).unwrap();
            let read = read_where(&nodes, &[(node(chain), shorter)]);
            assert_eq!(read, (Ok(()), rungs as usize));
        }
    }

    #[test]
    fn a_stand_in_of_the_same_shape_and_no_taller_costs_what_reads_it_nothing() {
        let same = node(9_999);
        let mut held: Vec<Node> = ladder(20, 10).iter().cloned().collect();
        held.push(made(same, notes(16)));
        let nodes = Nodes::new(held).unwrap();
        assert_eq!(read_where(&nodes, &[(node(10), same)]), (Ok(()), 0));
        // One taller has each stage that reads it resolved again, once.
        let (once, twice) = (node(10_000), node(10_001));
        let nodes = changed(
            &nodes,
            [
                Edit::Add(made(once, apply(Transform::Reverse, node(9), &[]))),
                Edit::Add(made(twice, apply(Transform::Reverse, once, &[]))),
            ],
        );
        let nodes = nodes.unwrap();
        assert_eq!(read_where(&nodes, &[(node(10), twice)]), (Ok(()), 20));
    }

    /// A rhythm of `length` steps.
    fn beats(length: usize) -> Body {
        Body::Rhythm {
            steps: vec![true; length],
        }
    }

    #[test]
    fn what_reads_a_stand_in_is_read_again_only_up_to_where_it_comes_out_as_in_the_song() {
        // A rhythm of one step stood in for by one of two, under a stack with a rhythm of
        // four: the stack comes round every four steps either way, so the ten reversals
        // above it read as in the song and none is read again.
        let (one, two, four, stack) = (node(1), node(2), node(3), node(4));
        let mut held = vec![
            made(one, beats(1)),
            made(two, beats(2)),
            made(four, beats(4)),
            made(stack, apply(Transform::Stack, one, &[four])),
        ];
        for number in 5..15 {
            let under = node(number - 1);
            held.push(made(node(number), apply(Transform::Reverse, under, &[])));
        }
        let nodes = Nodes::new(held).unwrap();
        assert_eq!(read_where(&nodes, &[(one, two)]), (Ok(()), 1));
        // A rhythm of three makes the stack come round every twelve, and each reversal
        // above it is read again.
        let three = node(15);
        let nodes = changed(&nodes, [Edit::Add(made(three, beats(3)))]).unwrap();
        assert_eq!(read_where(&nodes, &[(one, three)]), (Ok(()), 11));
    }

    #[test]
    fn a_node_stood_in_for_that_reads_what_changes_is_taken_up_and_passed_by() {
        // A reversal of a rhythm of one step reads it as a rhythm of two where the place
        // stands that in for it; the place stands another rhythm in for the reversal
        // too, which is taken up as a reader of what changed, counted, and passed by: it
        // is read nowhere there. A reversal of it reads what stands in for it, and is
        // read again only where that comes out otherwise than the reversal in the song.
        let (one, two, rev, above) = (node(1), node(2), node(3), node(4));
        let nodes = |instead: usize| {
            let held = vec![
                made(one, beats(1)),
                made(two, beats(2)),
                made(rev, apply(Transform::Reverse, one, &[])),
                made(above, apply(Transform::Reverse, rev, &[])),
                made(node(5), beats(instead)),
            ];
            Nodes::new(held).unwrap()
        };
        let place: &[_] = &[(one, two), (rev, node(5))];
        assert_eq!(read_where(&nodes(1), place), (Ok(()), 1));
        assert_eq!(read_where(&nodes(3), place), (Ok(()), 2));
    }

    #[test]
    fn a_node_stood_in_for_only_elsewhere_is_read_as_in_the_song() {
        // One place stands a rhythm in for the root of ten reversals, and another a
        // rhythm in for one beside them under a stack: where the second is checked, the
        // reversals are read as in the song, and only the stack is read again.
        let (root, other, one, two, stack) = (node(1), node(2), node(20), node(21), node(22));
        let mut held = vec![
            made(root, beats(4)),
            made(other, beats(8)),
            made(one, beats(1)),
            made(two, beats(2)),
        ];
        for number in 3..13 {
            let under = match number {
                3 => root,
                _ => node(number - 1),
            };
            held.push(made(node(number), apply(Transform::Reverse, under, &[])));
        }
        held.push(made(stack, apply(Transform::Stack, one, &[node(12)])));
        let nodes = Nodes::new(held).unwrap();
        let first: &[_] = &[(root, other)];
        let second: &[_] = &[(one, two)];
        let read = read_in_turn(&nodes, &[first, second]);
        assert_eq!(read, [(Ok(()), 11), (Ok(()), 1)]);
    }

    #[test]
    fn a_stand_in_is_checked_against_only_what_reads_what_it_stands_in_for() {
        // However many nodes the graph holds, standing one in resolves the nodes that
        // read it and no others.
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
            read_where(&nodes, &[(RHYTHM, other)])
        };
        assert_eq!(walked(10), (Ok(()), 1));
        assert_eq!(walked(1_000), (Ok(()), 1));
    }
}
