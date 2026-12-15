//! Whether reading a node ever comes back to reading it through what moves its settings.
//!
//! A modulation moves a setting of a node, directly or through the macros it turns, and
//! its curve is a node: reading the node reads the setting, which reads the curve. Where
//! the curve reads, at any remove, the node whose setting it moves, reading that node
//! never ends. Nodes read each other through their inputs and through these moves, and
//! the two kinds of reading are followed together.

use super::{Parts, Refused};
use crate::address::{Address, Target};
use crate::arrangement::section::SettingsRef;
use crate::material::nodes::{Reading, Readings, Spent};
use crate::material::replacements::Replacements;
use cadence_id::{ModulationId, NodeId};
use std::collections::{HashMap, HashSet};

/// Refuses a modulation whose curve reads, at any remove, a node whose setting it moves:
/// everywhere, or only in a section or instance of `scoped`, which reads some nodes in
/// place of others.
///
/// Where reading comes round only in a section or an instance, it comes round through
/// a node read there in place of one it stands in for, and what is read there in place of
/// one is read, at any remove, by the curve of a modulation on the way round; so only one
/// that stands in for a node some curve reads is followed. There, what is read in place
/// of each node is followed through what it reads as it is read there, as far as
/// anything stood in for anywhere is read beneath it. Each stand-in a section or an
/// instance is looked through for that, each node come to up from what is stood in for,
/// and each node followed, is spent from `readings` before it is; one that stands in for
/// no node a curve reads costs its stand-ins, looked through once.
pub(super) fn feedback(
    parts: &Parts<'_>,
    scoped: &[(SettingsRef, Replacements)],
    readings: &mut Readings,
) -> Result<(), Refused> {
    let Some(reads) = Reads::new(parts) else {
        return Ok(());
    };
    let everywhere = parts.nodes.iter().map(|node| node.id()).collect();
    if let Some(modulation) = reads.around(everywhere, |_| None) {
        let at = None;
        return Err(Refused::Feedback { modulation, at });
    }
    let curved = reads.curved();
    let mut touched = None;
    for (at, replacements) in scoped {
        let spent = |Spent| Refused::Readings { at: *at };
        let count = replacements.len();
        readings.spend(Reading::StandIn, count).map_err(spent)?;
        if !replacements.nodes().any(|node| curved.contains(&node)) {
            continue;
        }
        // Everything any section or instance stands in for is marked once, up from
        // each node stood in for.
        let touched = match &mut touched {
            Some(touched) => touched,
            None => {
                let stood_in = parts.arrangement.settings();
                let stood_in = stood_in.flat_map(|(_, settings)| settings.stand_ins.iter());
                let marked = reads.touched(stood_in.map(|(node, _)| node), readings);
                touched.insert(marked.map_err(spent)?)
            }
        };
        readings.spend(Reading::StandIn, count).map_err(spent)?;
        let around = reads.around_in(replacements, touched, readings);
        if let Some(modulation) = around.map_err(spent)? {
            let at = Some(*at);
            return Err(Refused::Feedback { modulation, at });
        }
    }
    Ok(())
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

    /// Every node the curve of a modulation that moves a node reads, at any remove, either
    /// way, the curves among them: in one walk of what they read.
    fn curved(&self) -> HashSet<NodeId> {
        let curves = self.moved.values().flatten().map(|(_, curve)| *curve);
        let mut pending: Vec<NodeId> = curves.collect();
        let mut curved = HashSet::new();
        while let Some(node) = pending.pop() {
            if curved.insert(node) {
                let read = self.read_by(node, &|_| None).into_iter();
                pending.extend(read.map(|(read, _)| read));
            }
        }
        curved
    }

    /// What a node reads, each with the modulation it is read through when it is a curve,
    /// with what `read` gives read in place of each, as [`Replacements::get`] gives it.
    fn read_by(
        &self,
        node: NodeId,
        read: &impl Fn(NodeId) -> Option<NodeId>,
    ) -> Vec<(NodeId, Option<ModulationId>)> {
        let inputs = self.parts.nodes.get(node).into_iter();
        let inputs = inputs.flat_map(|held| held.body().inputs().map(|input| (input, None)));
        let curves = self.moved.get(&node).into_iter().flatten();
        let curves = curves.map(|(modulation, curve)| (*curve, Some(*modulation)));
        let read = |id| read(id).unwrap_or(id);
        inputs
            .chain(curves)
            .map(|(id, by)| (read(id), by))
            .collect()
    }

    /// Every node that reads one of `stood_in`, at any remove, either way, those
    /// included: only one of these can read otherwise anywhere. In one walk up from them,
    /// each node come to spent from `readings` first.
    fn touched(
        &self,
        stood_in: impl IntoIterator<Item = NodeId>,
        readings: &mut Readings,
    ) -> Result<HashSet<NodeId>, Spent> {
        let mut touched = HashSet::new();
        let mut pending: Vec<NodeId> = stood_in.into_iter().collect();
        while let Some(node) = pending.pop() {
            readings.spend(Reading::Marked, 1)?;
            if touched.insert(node) {
                pending.extend(self.readers.get(&node).into_iter().flatten());
            }
        }
        Ok(touched)
    }

    /// A modulation whose curve comes round to a node it moves where `replacements` gives
    /// what is read in place of some nodes. Round there passes through what is read in
    /// place of one, and every node on it reads, at any remove, something `touched`
    /// holds; so only those are followed, from what is read in place of each node, each
    /// spent from `readings` before it is followed and then looked round.
    fn around_in(
        &self,
        replacements: &Replacements,
        touched: &HashSet<NodeId>,
        readings: &mut Readings,
    ) -> Result<Option<ModulationId>, Spent> {
        let read = |node| replacements.get(node);
        let ends = replacements.iter().map(|(_, end)| end);
        let mut pending: Vec<NodeId> = ends.filter(|end| touched.contains(end)).collect();
        let mut followed = HashSet::new();
        while let Some(node) = pending.pop() {
            if !followed.insert(node) {
                continue;
            }
            readings.spend(Reading::Followed, 1)?;
            let read = self.read_by(node, &read).into_iter().map(|(read, _)| read);
            pending.extend(read.filter(|read| touched.contains(read) && !followed.contains(read)));
        }
        Ok(self.around(followed.into_iter().collect(), read))
    }

    /// A modulation whose curve comes round to a node it moves among `nodes`, where `read`
    /// gives the node read in place of each of those it names. Only what `nodes` hold is
    /// followed, each asking `read` once for each node it reads.
    fn around(
        &self,
        mut nodes: Vec<NodeId>,
        read: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Option<ModulationId> {
        nodes.sort_unstable();
        let place: HashMap<NodeId, usize> =
            nodes.iter().enumerate().map(|(at, id)| (*id, at)).collect();
        let edges: Vec<Vec<(usize, Option<ModulationId>)>> = nodes
            .iter()
            .map(|node| {
                let read = self.read_by(*node, &read).into_iter();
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

#[cfg(test)]
mod tests;
