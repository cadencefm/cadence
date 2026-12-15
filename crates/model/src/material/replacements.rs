//! What is read in place of a node where some nodes stand in for others.
//!
//! A section or an instance stands one node in for another a pair at a time, and a node
//! that stands in may be stood in for in turn: what is read wherever a node is named is
//! the last of that chain. [`Replacements`] works the chains of one section or instance
//! out once, and a walk of the graph there reads through it without following a chain.

use super::nodes::{Halt, Mistyped, Reading, Readings, MAX_CHAIN};
use cadence_id::NodeId;
use std::collections::HashMap;

/// What a section, or one instance of it, reads in place of each node it stands
/// another in for: the last of the chain of stand-ins from the node, which is no more
/// than [`MAX_CHAIN`] stand-ins long and never comes back to a node on it. A node is
/// looked up by a binary search of those stood in for, so a lookup costs the logarithm
/// of how many there are, whatever the length of the chains.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Replacements {
    /// Each node stood in for, with the node read in its place, in the order of the
    /// nodes stood in for.
    ends: Vec<(NodeId, NodeId)>,
}

impl Replacements {
    /// What is read in place of each of `nodes`, where `stand_in` gives the node that
    /// stands in for a node directly. Each chain is followed once, however many of
    /// `nodes` lead into it: `stand_in` is asked once for each node of a chain, and each
    /// ask is spent from `readings` before it is made. Refused where a chain comes back
    /// to a node on it, or runs to more than [`MAX_CHAIN`] stand-ins, and stopped where
    /// the asks would be too many.
    pub(crate) fn follow(
        nodes: impl IntoIterator<Item = NodeId>,
        mut stand_in: impl FnMut(NodeId) -> Option<NodeId>,
        readings: &mut Readings,
    ) -> Result<Self, Halt> {
        let mut chains = Chains::new(|node| {
            readings.spend(Reading::StandIn, 1)?;
            Ok::<_, Halt>(stand_in(node))
        });
        let mut ends = Vec::new();
        for node in nodes {
            let end = chains.end(node)?;
            if end != node {
                ends.push((node, end));
            }
        }
        ends.sort_unstable_by_key(|(node, _)| *node);
        ends.dedup_by_key(|(node, _)| *node);
        Ok(Self { ends })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// How many nodes are stood in for.
    pub(crate) fn len(&self) -> usize {
        self.ends.len()
    }

    /// The node read in place of `node`, when another is.
    pub(crate) fn get(&self, node: NodeId) -> Option<NodeId> {
        let at = self
            .ends
            .binary_search_by_key(&node, |(stood_in, _)| *stood_in);
        at.ok().map(|at| self.ends[at].1)
    }

    /// Each node stood in for, in order.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.ends.iter().map(|(node, _)| *node)
    }

    /// Each node stood in for, in order, with the node read in its place.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        self.ends.iter().copied()
    }
}

/// How far the chain from a node is known.
#[derive(Clone, Copy, Debug)]
enum Followed {
    /// On the chain being followed: come to again, the chain comes back to it.
    On,
    /// The last node of the chain, and how many stand-ins lead to it.
    End { end: NodeId, hops: usize },
}

/// Chains of stand-ins given a pair at a time, each followed once and remembered for
/// every node on it. `stand_in` gives the node that stands in for a node directly, or
/// why it was not asked.
pub(crate) struct Chains<F> {
    stand_in: F,
    known: HashMap<NodeId, Followed>,
}

impl<F, E> Chains<F>
where
    F: FnMut(NodeId) -> Result<Option<NodeId>, E>,
    E: From<Mistyped>,
{
    pub(crate) fn new(stand_in: F) -> Self {
        Self {
            stand_in,
            known: HashMap::new(),
        }
    }

    /// The node read wherever `node` is named: the last of the chain from it, which is
    /// the node itself where nothing stands in for it. Only the nodes of the chain not
    /// already followed are asked for.
    pub(crate) fn end(&mut self, node: NodeId) -> Result<NodeId, E> {
        let mut path = Vec::new();
        let mut at = node;
        let (end, mut hops) = loop {
            match self.known.get(&at) {
                Some(Followed::End { end, hops }) => break (*end, *hops),
                Some(Followed::On) => return Err(Mistyped::Cycle(at).into()),
                None => {}
            }
            let Some(next) = (self.stand_in)(at)? else {
                self.known.insert(at, Followed::End { end: at, hops: 0 });
                break (at, 0);
            };
            if path.len() == MAX_CHAIN {
                return Err(Mistyped::LongChain.into());
            }
            self.known.insert(at, Followed::On);
            path.push(at);
            at = next;
        };
        for on in path.into_iter().rev() {
            hops += 1;
            if hops > MAX_CHAIN {
                return Err(Mistyped::LongChain.into());
            }
            self.known.insert(on, Followed::End { end, hops });
        }
        Ok(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u64) -> NodeId {
        NodeId::new(id).unwrap()
    }

    /// Each node of `1..=hops` stood in for by the next.
    fn chain(hops: u64) -> impl Fn(NodeId) -> Option<NodeId> {
        move |at: NodeId| (at.get() <= hops).then(|| node(at.get() + 1))
    }

    /// What is read in place of each of `nodes`, and how many stand-ins were asked for.
    fn followed(
        nodes: impl IntoIterator<Item = NodeId>,
        stand_in: impl FnMut(NodeId) -> Option<NodeId>,
    ) -> (Result<Replacements, Halt>, usize) {
        let mut readings = Readings::new(usize::MAX);
        let read = Replacements::follow(nodes, stand_in, &mut readings);
        (read, readings.spent())
    }

    #[test]
    fn a_chain_is_read_to_its_end_and_no_further_than_the_limit() {
        // A chain holds as many as 32 stand-ins.
        let (read, _) = followed((1..=32).map(node), chain(32));
        let read = read.unwrap();
        assert!((1..=32).all(|at| read.get(node(at)) == Some(node(33))));
        assert_eq!(read.get(node(33)), None);
        assert_eq!(read.nodes().count(), 32);

        let long = Halt::Mistyped(Mistyped::LongChain);
        let (longer, _) = followed((1..=33).map(node), chain(33));
        assert_eq!(longer, Err(long));
        // Even from its far end, where the rest of it is followed already.
        let (longer, _) = followed((1..=33).rev().map(node), chain(33));
        assert_eq!(longer, Err(long));
    }

    #[test]
    fn a_chain_past_the_limit_is_refused_having_asked_for_no_more_than_one_past_it() {
        let (read, asked) = followed([node(1)], chain(1000));
        assert_eq!(read, Err(Halt::Mistyped(Mistyped::LongChain)));
        assert_eq!(asked, 33);
    }

    #[test]
    fn following_stops_before_the_ask_that_would_be_one_too_many() {
        let mut readings = Readings::new(10);
        let read = Replacements::follow([node(1)], chain(20), &mut readings);
        assert_eq!((read, readings.spent()), (Err(Halt::Spent), 10));
    }

    #[test]
    fn a_node_nothing_stands_in_for_is_read_as_itself_and_is_not_among_them() {
        let (read, _) = followed([node(1), node(5)], chain(2));
        let read = read.unwrap();
        assert_eq!(read.nodes().collect::<Vec<_>>(), [node(1)]);
        assert_eq!(
            (read.get(node(1)), read.get(node(5))),
            (Some(node(3)), None)
        );
    }

    #[test]
    fn a_chain_that_comes_back_is_refused_at_the_node_met_again() {
        let round = |at: NodeId| Some(node(at.get() % 3 + 1));
        let (read, _) = followed([node(2)], round);
        assert_eq!(read, Err(Halt::Mistyped(Mistyped::Cycle(node(2)))));
    }

    #[test]
    fn each_stand_in_is_asked_for_once_however_many_chains_lead_into_it() {
        // Every node of a long chain stood in for: the chain is followed once.
        for hops in [4, 16] {
            let (read, asked) = followed((1..=hops).map(node), chain(hops));
            assert_eq!(read.unwrap().nodes().count() as u64, hops);
            assert_eq!(asked as u64, hops + 1);
        }
    }
}
