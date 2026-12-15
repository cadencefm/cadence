//! Whether reading a node ever comes back to reading it through what moves its settings.
//!
//! A modulation moves a setting of a node, directly or through the macros it turns, and
//! its curve is a node: reading the node reads the setting, which reads the curve. Where
//! the curve reads, at any remove, the node whose setting it moves, reading that node
//! never ends. Nodes read each other through their inputs and through these moves, and
//! the two kinds of reading are followed together.

use super::Parts;
use crate::address::{Address, Target};
use crate::arrangement::section::SettingsRef;
use crate::material::nodes::MAX_DEPTH;
use cadence_id::{ModulationId, NodeId};
use std::collections::{HashMap, HashSet};

/// A modulation whose curve reads, at any remove, a node whose setting it moves, and
/// where it does: everywhere, or only in the section or instance named, which stands
/// some nodes in for others.
pub(super) fn feedback(parts: &Parts<'_>) -> Option<(ModulationId, Option<SettingsRef>)> {
    let reads = Reads::new(parts)?;
    if let Some(modulation) = reads.around(None, |_| None) {
        return Some((modulation, None));
    }
    let arrangement = parts.arrangement;
    for section in arrangement.sections() {
        let stand_ins = &section.settings.stand_ins;
        let stood_in = stand_ins.iter().map(|(node, _)| node);
        let modulation = reads.around(Some(stood_in.collect()), |node| stand_ins.get(node));
        if let Some(modulation) = modulation {
            return Some((modulation, Some(SettingsRef::Section(section.id))));
        }
    }
    for placed in arrangement.form() {
        let (own, shared) = (
            &placed.instance.settings.stand_ins,
            &placed.section.settings.stand_ins,
        );
        // With none of its own, an instance reads as its section does.
        if own.is_empty() {
            continue;
        }
        let stood_in = own.iter().chain(shared.iter()).map(|(node, _)| node);
        let modulation = reads.around(Some(stood_in.collect()), |node| placed.stand_in(node));
        if let Some(modulation) = modulation {
            return Some((modulation, Some(SettingsRef::Instance(placed.instance.id))));
        }
    }
    None
}

/// The nodes whose settings each modulation moves, directly or through the macro it
/// turns, with the modulation and its curve. A macro turns no macro, so a modulation
/// reaches no further than the targets of the one macro it turns.
fn moved(parts: &Parts<'_>) -> HashMap<NodeId, Vec<(ModulationId, NodeId)>> {
    let reach = |target: Target| -> Vec<NodeId> {
        let node = |target: Target| match target {
            Target::Param(Address::Node { node, .. }) => Some(node),
            _ => None,
        };
        match target {
            Target::Param(Address::Macro(slot)) => {
                let held = parts.macros.get(slot);
                let bindings = held.map_or(&[][..], |held| held.bindings());
                bindings
                    .iter()
                    .filter_map(|binding| node(binding.target()))
                    .collect()
            }
            target => node(target).into_iter().collect(),
        }
    };
    let mut moved: HashMap<NodeId, Vec<(ModulationId, NodeId)>> = HashMap::new();
    for modulation in parts.modulations.iter() {
        for node in reach(modulation.target) {
            let by = (modulation.id, modulation.node);
            moved.entry(node).or_default().push(by);
        }
    }
    moved
}

/// Who reads what: each node's inputs, and the curve of each modulation that moves one
/// of its settings.
struct Reads<'p> {
    parts: &'p Parts<'p>,
    moved: HashMap<NodeId, Vec<(ModulationId, NodeId)>>,
    /// The nodes that read each node, either way.
    readers: HashMap<NodeId, Vec<NodeId>>,
}

impl<'p> Reads<'p> {
    /// Who reads what, when any modulation moves a node: none can come round otherwise.
    fn new(parts: &'p Parts<'p>) -> Option<Self> {
        let moved = moved(parts);
        if moved.is_empty() {
            return None;
        }
        let mut readers: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for node in parts.nodes.iter() {
            let id = node.id();
            let curves = moved
                .get(&id)
                .into_iter()
                .flatten()
                .map(|(_, curve)| *curve);
            for read in node.body().inputs().chain(curves) {
                readers.entry(read).or_default().push(id);
            }
        }
        Some(Self {
            parts,
            moved,
            readers,
        })
    }

    /// What a node reads, each with the modulation it is read through when it is a curve,
    /// with each node `replaced` stands another in for read in its place.
    fn read_by(
        &self,
        node: NodeId,
        replaced: &impl Fn(NodeId) -> Option<NodeId>,
    ) -> Vec<(NodeId, Option<ModulationId>)> {
        // Followed no further than reading resolves, which refuses a longer chain.
        let read = |mut id: NodeId| {
            for _ in 0..MAX_DEPTH {
                match replaced(id) {
                    Some(next) if next != id => id = next,
                    _ => break,
                }
            }
            id
        };
        let inputs = self.parts.nodes.get(node).into_iter();
        let inputs = inputs.flat_map(|held| held.body().inputs().map(|input| (input, None)));
        let curves = self.moved.get(&node).into_iter().flatten();
        let curves = curves.map(|(modulation, curve)| (*curve, Some(*modulation)));
        inputs
            .chain(curves)
            .map(|(id, by)| (read(id), by))
            .collect()
    }

    /// A modulation whose curve comes round to a node it moves, where `replaced` stands
    /// nodes in for those in `stood_in`. With `stood_in` named, only the nodes that read
    /// one of them, at any remove, read otherwise than everywhere, so only they are
    /// followed; without, every node is.
    fn around(
        &self,
        stood_in: Option<Vec<NodeId>>,
        replaced: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Option<ModulationId> {
        let mut nodes: Vec<NodeId> = match stood_in {
            None => self.parts.nodes.iter().map(|node| node.id()).collect(),
            Some(stood_in) => {
                let mut above = HashSet::new();
                let mut pending = stood_in;
                while let Some(node) = pending.pop() {
                    if above.insert(node) {
                        pending.extend(self.readers.get(&node).into_iter().flatten());
                    }
                }
                above.into_iter().collect()
            }
        };
        nodes.sort_unstable();
        let place: HashMap<NodeId, usize> =
            nodes.iter().enumerate().map(|(at, id)| (*id, at)).collect();
        let edges: Vec<Vec<(usize, Option<ModulationId>)>> = nodes
            .iter()
            .map(|node| {
                let read = self.read_by(*node, &replaced).into_iter();
                read.filter_map(|(id, by)| Some((*place.get(&id)?, by)))
                    .collect()
            })
            .collect();
        let round = rounds(&edges);
        let closing = edges.iter().enumerate().flat_map(|(from, edges)| {
            let round = &round;
            edges.iter().filter_map(move |(to, by)| {
                let by = (*by)?;
                (round[from] == round[*to]).then_some(by)
            })
        });
        closing.min()
    }
}

/// For each vertex of a graph given by its edges, the round it is in: two vertices share
/// a round when each reaches the other. Walked without recursion, so a graph however deep
/// is walked in the room of a list.
fn rounds(edges: &[Vec<(usize, Option<ModulationId>)>]) -> Vec<usize> {
    let mut walk = Rounds {
        order: vec![None; edges.len()],
        low: vec![0; edges.len()],
        held: vec![false; edges.len()],
        round: vec![0; edges.len()],
        stack: Vec::new(),
        walking: Vec::new(),
        next: 0,
        rounds: 0,
    };
    for root in 0..edges.len() {
        if walk.order[root].is_none() {
            walk.from(root, edges);
        }
    }
    walk.round
}

/// A walk finding the rounds of a graph: the order each vertex was come to in, the
/// earliest it reaches back to, which are on the stack of those not yet in a round, and
/// the vertices being walked with the next edge of each.
struct Rounds {
    order: Vec<Option<usize>>,
    low: Vec<usize>,
    held: Vec<bool>,
    round: Vec<usize>,
    stack: Vec<usize>,
    walking: Vec<(usize, usize)>,
    next: usize,
    rounds: usize,
}

impl Rounds {
    fn enter(&mut self, vertex: usize) {
        self.order[vertex] = Some(self.next);
        self.low[vertex] = self.next;
        self.next += 1;
        self.stack.push(vertex);
        self.held[vertex] = true;
        self.walking.push((vertex, 0));
    }

    fn from(&mut self, root: usize, edges: &[Vec<(usize, Option<ModulationId>)>]) {
        self.enter(root);
        while let Some(&(vertex, edge)) = self.walking.last() {
            if let Some(&(to, _)) = edges[vertex].get(edge) {
                if let Some(walking) = self.walking.last_mut() {
                    walking.1 += 1;
                }
                match self.order[to] {
                    None => self.enter(to),
                    Some(order) if self.held[to] => {
                        self.low[vertex] = self.low[vertex].min(order);
                    }
                    Some(_) => {}
                }
                continue;
            }
            self.walking.pop();
            if let Some(&(parent, _)) = self.walking.last() {
                self.low[parent] = self.low[parent].min(self.low[vertex]);
            }
            if Some(self.low[vertex]) == self.order[vertex] {
                while let Some(member) = self.stack.pop() {
                    self.held[member] = false;
                    self.round[member] = self.rounds;
                    if member == vertex {
                        break;
                    }
                }
                self.rounds += 1;
            }
        }
    }
}
