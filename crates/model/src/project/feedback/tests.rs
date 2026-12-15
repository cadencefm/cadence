//! What checking the sections and instances of a project costs, counted as the times a
//! stand-in is asked for: by the chains of stand-ins as they are worked out, by the
//! walk of the graph, and by the search for a modulation that comes round.

use super::*;
use crate::arrangement::section::{Instance, Section, SectionName, Settings, StandIn};
use crate::arrangement::sheet::Sheet;
use crate::arrangement::Arrangement;
use crate::macros::{self, Binding, Macro, MacroSlot, Macros};
use crate::material::kind::ValueUnit;
use crate::material::node::{Body, Node, NodeName};
use crate::material::nodes::{Mistyped, Nodes};
use crate::material::transform::{NodeParam, Transform};
use crate::modulation::{self, Modulation, Modulations};
use crate::project::{Project, Refused};
use crate::song::Song;
use cadence_id::{id, InstanceId, ModulationId, SectionId};
use cadence_music::curve::{Point, ValueMode};
use cadence_music::tempo::BarCount;
use cadence_notation::name;
use cadence_sound::mixer::Mixer;
use std::cell::Cell;

/// A song of `scopes` sections, each placed once, in each of which a node every stack
/// reads is stood in for by the first of a chain of `chain` stand-ins, by the section
/// and by its instance alike. Each of the hundred stacks reads it `inputs` times; the
/// last of the chain is made of `below` nodes beneath it; and one modulation moves a
/// shift by a share.
#[derive(Clone, Copy)]
struct Chained {
    scopes: u64,
    chain: u64,
    inputs: u64,
    below: u64,
}

const STACKS: u64 = 100;
const READ: u64 = 1;

impl Chained {
    fn node(id: u64, body: Body) -> Node {
        let name = NodeName::new(&format!("N{id}")).unwrap();
        Node::new(NodeId::new(id).unwrap(), Some(name), body).unwrap()
    }

    fn rhythm(id: u64) -> Node {
        Self::node(
            id,
            Body::Rhythm {
                steps: vec![true; 1 + id as usize % 3],
            },
        )
    }

    fn applied(id: u64, transform: Transform, main: u64, sides: Vec<u64>) -> Node {
        let at = |id: u64| NodeId::new(id).unwrap();
        let body = Body::Apply {
            transform,
            bypassed: false,
            main: at(main),
            sides: sides.into_iter().map(at).collect(),
        };
        Self::node(id, body)
    }

    fn share(id: u64) -> Node {
        let body = Body::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![Point {
                step: 0,
                value: 0.5,
            }],
        };
        Self::node(id, body)
    }

    /// The nodes of the chain after the node read: its stand-ins, in turn.
    fn link(&self, at: u64) -> u64 {
        READ + at
    }

    fn project(self) -> Project {
        let last = self.link(self.chain);
        let mut nodes: Vec<Node> = (READ..last).map(Self::rhythm).collect();
        // The last of the chain is the top of a column of reversals.
        let beneath = |depth: u64| 1_000 + depth;
        nodes.push(match self.below {
            0 => Self::rhythm(last),
            _ => Self::applied(last, Transform::Reverse, beneath(1), Vec::new()),
        });
        for depth in 1..=self.below {
            nodes.push(match depth {
                _ if depth == self.below => Self::rhythm(beneath(depth)),
                _ => Self::applied(
                    beneath(depth),
                    Transform::Reverse,
                    beneath(depth + 1),
                    Vec::new(),
                ),
            });
        }
        for stack in 0..STACKS {
            let sides = vec![READ; self.inputs as usize - 1];
            nodes.push(Self::applied(2_000 + stack, Transform::Stack, READ, sides));
        }
        let (curve, shifted, other) = (3_000, 3_001, 3_002);
        nodes.push(Self::share(curve));
        let shift = Transform::Shift { steps: 0 };
        nodes.push(Self::applied(shifted, shift, curve, Vec::new()));
        nodes.push(Self::share(other));

        let chain = || {
            let link = |at: u64| NodeId::new(self.link(at)).unwrap();
            let pairs = (0..self.chain).map(|at| StandIn::new(link(at), link(at + 1)).unwrap());
            Settings {
                stand_ins: pairs.collect(),
                ..Settings::default()
            }
        };
        let sections = (0..self.scopes).map(|index| Section {
            settings: chain(),
            ..Section::new(
                SectionId::new(1 + index).unwrap(),
                SectionName::new(&format!("S{index}")).unwrap(),
                16,
            )
        });
        let instances = (0..self.scopes).map(|index| Instance {
            settings: chain(),
            ..Instance::new(
                InstanceId::new(1 + index).unwrap(),
                SectionId::new(1 + index).unwrap(),
                16 * index as u32,
            )
        });
        let arrangement = Arrangement::new(
            Vec::new(),
            Sheet::default(),
            sections.collect(),
            instances.collect(),
        );
        let mut modulations = Modulations::default();
        let moving = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Move"),
            target: Target::Param(Address::Node {
                node: NodeId::new(shifted).unwrap(),
                param: NodeParam::ShiftSteps,
            }),
            node: NodeId::new(other).unwrap(),
        };
        modulations.apply(modulation::Edit::Add(moving)).unwrap();
        let song = Song {
            bars: BarCount::new(self.scopes as usize).unwrap(),
            ..Song::titled(name!("Chained"))
        };
        Project::new(
            song,
            Nodes::new(nodes).unwrap(),
            Mixer::default(),
            arrangement.unwrap(),
            modulations,
            Macros::default(),
        )
        .unwrap()
    }

    /// How many times checking each section and instance asks for a stand-in, as a
    /// project made whole checks them: as their chains are worked out, as the graph is
    /// walked again there, and as a modulation that comes round there is looked for.
    fn asked(self) -> usize {
        let project = self.project();
        let parts = project.parts();
        let resolved = project.nodes().resolutions().unwrap();
        let mut room = resolved.room();
        let reads = Reads::new(&parts).unwrap();
        let asked = Cell::new(0);
        let mut scope = |stood_in: Vec<NodeId>, stand_in: &dyn Fn(NodeId) -> _| {
            let count = || asked.set(asked.get() + 1);
            let stand_in = |node| {
                count();
                stand_in(node)
            };
            let replacements = Replacements::follow(stood_in, stand_in).unwrap();
            let read = |node| {
                count();
                replacements.get(node)
            };
            let stood_in = replacements.nodes();
            assert_eq!(resolved.stood_in(&mut room, stood_in, read), Ok(()));
            let stood_in = replacements.nodes().collect();
            assert_eq!(reads.around(Some(stood_in), read), None);
        };
        let arrangement = project.arrangement();
        for section in arrangement.sections() {
            let stand_ins = &section.settings.stand_ins;
            let stood_in = stand_ins.iter().map(|(node, _)| node).collect();
            scope(stood_in, &|node| stand_ins.get(node));
        }
        for placed in arrangement.form() {
            let (own, shared) = (
                &placed.instance.settings.stand_ins,
                &placed.section.settings.stand_ins,
            );
            let stood_in = own.iter().chain(shared.iter()).map(|(node, _)| node);
            scope(stood_in.collect(), &|node| placed.stand_in(node));
        }
        asked.get()
    }
}

const SHAPE: Chained = Chained {
    scopes: 8,
    chain: 8,
    inputs: 4,
    below: 4,
};

#[test]
fn each_section_and_instance_costs_its_stand_ins_and_the_nodes_that_read_what_they_stand_in_for() {
    // What lies below what is stood in is known already, and is not walked again.
    let deeper = Chained { below: 16, ..SHAPE };
    assert_eq!(SHAPE.asked(), deeper.asked());

    // Twice the sections and instances cost no more than twice as much.
    let more = Chained {
        scopes: 16,
        ..SHAPE
    };
    let (few, many) = (SHAPE.asked(), more.asked());
    assert!(many <= 2 * few, "{few} then {many}");

    // A chain twice as long costs no more than twice the stand-ins it adds: each chain is
    // followed once, and what each node reads is looked up without following one.
    let longer = Chained { chain: 16, ..SHAPE };
    let added = 2 * SHAPE.scopes * SHAPE.chain;
    let (short, long) = (SHAPE.asked(), longer.asked());
    assert!(long - short <= 2 * added as usize, "{short} then {long}");

    // Twice the inputs cost no more than twice the inputs added, in each section and
    // instance: each is read once, and once more in looking for a modulation that comes
    // round.
    let wider = Chained { inputs: 8, ..SHAPE };
    let added = STACKS * SHAPE.inputs * 2 * SHAPE.scopes;
    let (narrow, wide) = (SHAPE.asked(), wider.asked());
    assert!(wide - narrow <= 2 * added as usize, "{narrow} then {wide}");
}

/// Small songs drawn the same way every run: a few curves, each a share or a shift, a
/// join or a reversal of earlier ones; modulations, and a macro, moving the shifts; and
/// sections and instances standing some curves in for others.
struct Drawn {
    state: u64,
}

impl Drawn {
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, count: u64) -> u64 {
        self.next() % count
    }

    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }

    /// Stand-ins of up to two pairs among `nodes` nodes, the last given for a node kept.
    fn stand_ins(&mut self, nodes: u64) -> Settings {
        let pairs = (0..self.below(3)).filter_map(|_| {
            let node = 1 + self.below(nodes);
            let stand_in = 1 + self.below(nodes);
            StandIn::new(NodeId::new(node)?, NodeId::new(stand_in)?).ok()
        });
        Settings {
            stand_ins: pairs.collect(),
            ..Settings::default()
        }
    }

    /// The parts of a song: its nodes, its modulations and macros, its sections and its
    /// instances, a bar each one after another.
    fn song(&mut self) -> (Vec<Node>, Modulations, Macros, Vec<Section>, Vec<Instance>) {
        let count = 3 + self.below(5);
        let mut nodes = Vec::new();
        let mut shifts = Vec::new();
        for id in 1..=count {
            let earlier = |drawn: &mut Self| 1 + drawn.below(id - 1);
            let node = match id {
                1 => Chained::share(id),
                _ if self.one_in(3) => Chained::share(id),
                _ => match self.below(3) {
                    0 => {
                        shifts.push(id);
                        let shift = Transform::Shift { steps: 0 };
                        Chained::applied(id, shift, earlier(self), Vec::new())
                    }
                    1 => {
                        let sides = (0..self.below(3)).map(|_| earlier(self)).collect();
                        Chained::applied(id, Transform::Concat, earlier(self), sides)
                    }
                    _ => Chained::applied(id, Transform::Reverse, earlier(self), Vec::new()),
                },
            };
            nodes.push(node);
        }
        let shifted = |node: u64| {
            Target::Param(Address::Node {
                node: NodeId::new(node).unwrap(),
                param: NodeParam::ShiftSteps,
            })
        };
        let slot = MacroSlot::ALL[0];
        let mut macros = Macros::default();
        let turned = !shifts.is_empty() && self.one_in(2);
        if turned {
            let held = Macro::new(name!("Turned"));
            macros.apply(macros::Edit::Add { slot, held }).unwrap();
            for _ in 0..1 + self.below(2) {
                let node = shifts[self.below(shifts.len() as u64) as usize];
                let binding = Binding::new(shifted(node), 0.0, 1.0).unwrap();
                macros.apply(macros::Edit::Bind { slot, binding }).unwrap();
            }
        }
        let mut modulations = Modulations::default();
        for number in 1..=self.below(4) {
            let target = match (turned && self.one_in(3), shifts.is_empty()) {
                (true, _) => Target::Param(Address::Macro(slot)),
                (false, false) => shifted(shifts[self.below(shifts.len() as u64) as usize]),
                (false, true) => continue,
            };
            let modulation = Modulation {
                id: ModulationId::new(number).unwrap(),
                name: name!("Move"),
                target,
                node: NodeId::new(1 + self.below(count)).unwrap(),
            };
            // A target another modulation moves already is left to that one.
            let _ = modulations.apply(modulation::Edit::Add(modulation));
        }
        let sections: Vec<_> = (0..1 + self.below(2))
            .map(|index| Section {
                settings: self.stand_ins(count),
                ..Section::new(
                    SectionId::new(1 + index).unwrap(),
                    SectionName::new(&format!("S{index}")).unwrap(),
                    16,
                )
            })
            .collect();
        let held = sections.len() as u64;
        let instances = (0..self.below(4))
            .map(|index| Instance {
                settings: self.stand_ins(count),
                ..Instance::new(
                    InstanceId::new(1 + index).unwrap(),
                    SectionId::new(1 + self.below(held)).unwrap(),
                    16 * index as u32,
                )
            })
            .collect();
        (nodes, modulations, macros, sections, instances)
    }
}

/// How a project of these parts comes out: whole, or refused for a section or an
/// instance whose stand-ins come round or have the graph come round, or for a
/// modulation that comes round to what it moves, everywhere or only in one of them.
#[derive(Debug, PartialEq)]
enum Outcome {
    Whole,
    StoodIn(SettingsRef),
    Feedback(ModulationId, Option<SettingsRef>),
}

/// The node read in place of each node where `hop` gives what stands in for a node
/// directly, each chain followed step by step; none where a chain comes back to a node
/// on it.
fn followed(
    nodes: &[NodeId],
    hop: &dyn Fn(NodeId) -> Option<NodeId>,
) -> Option<HashMap<NodeId, NodeId>> {
    let mut read = HashMap::new();
    for &node in nodes {
        let mut passed = vec![node];
        let mut at = node;
        while let Some(next) = hop(at) {
            if passed.contains(&next) {
                return None;
            }
            passed.push(next);
            at = next;
        }
        read.insert(node, at);
    }
    Some(read)
}

/// Whether `from` reaches `to` by `edges`, or is it.
fn reaches(edges: &HashMap<NodeId, Vec<NodeId>>, from: NodeId, to: NodeId) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![from];
    while let Some(at) = pending.pop() {
        if at == to {
            return true;
        }
        if seen.insert(at) {
            pending.extend(edges.get(&at).into_iter().flatten());
        }
    }
    false
}

/// What a whole project of these parts is, worked out by brute force: each chain
/// followed step by step, and each modulation asked whether its curve reaches what it
/// moves.
fn outcome(project_parts: &Parts<'_>, sections: &[Section], instances: &[Instance]) -> Outcome {
    let nodes: Vec<NodeId> = project_parts.nodes.iter().map(|node| node.id()).collect();
    let inputs = |node: NodeId| -> Vec<NodeId> {
        let held = project_parts.nodes.get(node).unwrap();
        held.body().inputs().collect()
    };
    let moves = |modulation: &Modulation| -> Vec<NodeId> {
        let node = |target: Target| match target {
            Target::Param(Address::Node { node, .. }) => Some(node),
            _ => None,
        };
        match modulation.target {
            Target::Param(Address::Macro(slot)) => {
                let held = project_parts.macros.get(slot).unwrap();
                held.bindings()
                    .iter()
                    .filter_map(|binding| node(binding.target()))
                    .collect()
            }
            target => node(target).into_iter().collect(),
        }
    };
    let section = |id: SectionId| sections.iter().find(|section| section.id == id).unwrap();
    // Every section, then every instance with stand-ins of its own, in the order they
    // play, with what stands in for a node there directly.
    type Hop<'a> = Box<dyn Fn(NodeId) -> Option<NodeId> + 'a>;
    let mut scopes: Vec<(SettingsRef, Hop<'_>)> = Vec::new();
    for held in sections {
        let at = SettingsRef::Section(held.id);
        scopes.push((at, Box::new(move |node| held.settings.stand_ins.get(node))));
    }
    let mut placed: Vec<&Instance> = instances.iter().collect();
    placed.sort_by_key(|instance| (instance.start, instance.id));
    for instance in placed {
        if instance.settings.stand_ins.is_empty() {
            continue;
        }
        let shared = &section(instance.section).settings.stand_ins;
        let own = &instance.settings.stand_ins;
        let at = SettingsRef::Instance(instance.id);
        scopes.push((at, Box::new(move |node| own.get(node).or(shared.get(node)))));
    }
    let mut read_in = Vec::new();
    for (at, hop) in &scopes {
        let Some(read) = followed(&nodes, hop) else {
            return Outcome::StoodIn(*at);
        };
        let graph: HashMap<NodeId, Vec<NodeId>> = (nodes.iter())
            .map(|&node| (node, inputs(node).into_iter().map(|id| read[&id]).collect()))
            .collect();
        let comes_round = graph
            .iter()
            .any(|(&node, read)| read.iter().any(|&input| reaches(&graph, input, node)));
        if comes_round {
            return Outcome::StoodIn(*at);
        }
        read_in.push((Some(*at), read));
    }
    let everywhere = nodes.iter().map(|&node| (node, node)).collect();
    for (at, read) in std::iter::once((None, everywhere)).chain(read_in) {
        let mut edges: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for &node in &nodes {
            let read_by = inputs(node).into_iter().map(|id| read[&id]);
            edges.entry(node).or_default().extend(read_by);
        }
        let mut curves = Vec::new();
        for modulation in project_parts.modulations.iter() {
            for node in moves(modulation) {
                let curve = read[&modulation.node];
                edges.entry(node).or_default().push(curve);
                curves.push((modulation.id, node, curve));
            }
        }
        let closing = curves
            .iter()
            .filter(|(_, node, curve)| reaches(&edges, *curve, *node));
        if let Some(modulation) = closing.map(|(modulation, _, _)| *modulation).min() {
            return Outcome::Feedback(modulation, at);
        }
    }
    Outcome::Whole
}

#[test]
fn what_is_stood_in_and_what_comes_round_are_what_brute_force_finds() {
    let mut drawn = Drawn { state: 2024 };
    let mut seen = HashMap::new();
    for _ in 0..16_000 {
        let (nodes, modulations, macros, sections, instances) = drawn.song();
        let arrangement = Arrangement::new(
            Vec::new(),
            Sheet::default(),
            sections.clone(),
            instances.clone(),
        )
        .unwrap();
        let bars = instances.len().max(1);
        let song = Song {
            bars: BarCount::new(bars).unwrap(),
            ..Song::titled(name!("Drawn"))
        };
        let nodes = Nodes::new(nodes).unwrap();
        let parts = Parts {
            song: &song,
            nodes: &nodes,
            mixer: &Mixer::default(),
            arrangement: &arrangement,
            modulations: &modulations,
            macros: &macros,
        };

        // What each section and instance reads in place of each node.
        let ids: Vec<NodeId> = nodes.iter().map(|node| node.id()).collect();
        let agrees = |replacements: Result<Replacements, Mistyped>, hop: &dyn Fn(_) -> _| match (
            replacements,
            followed(&ids, hop),
        ) {
            (Ok(replacements), Some(read)) => ids
                .iter()
                .all(|&node| replacements.get(node).unwrap_or(node) == read[&node]),
            (Err(_), None) => true,
            _ => false,
        };
        for section in arrangement.sections() {
            let stand_ins = &section.settings.stand_ins;
            let replacements = stand_ins.replacements();
            assert!(
                agrees(replacements, &|node| stand_ins.get(node)),
                "{section:?}"
            );
        }
        for placed in arrangement.form() {
            let replacements = placed.replacements();
            assert!(
                agrees(replacements, &|node| placed.stand_in(node)),
                "{placed:?}"
            );
        }

        // Whether the project is whole, or where it comes round.
        let expected = outcome(&parts, &sections, &instances);
        let made = Project::new(
            song.clone(),
            nodes.clone(),
            Mixer::default(),
            arrangement.clone(),
            modulations.clone(),
            macros.clone(),
        );
        let found = match made {
            Ok(_) => Outcome::Whole,
            Err(Refused::StoodIn { at, .. }) => Outcome::StoodIn(at),
            Err(Refused::Feedback { modulation, at }) => Outcome::Feedback(modulation, at),
            Err(refused) => panic!("a drawn song is refused otherwise: {refused:?}"),
        };
        assert_eq!(
            found, expected,
            "{nodes:?} {modulations:?} {macros:?} {arrangement:?}"
        );
        let kind = match expected {
            Outcome::Whole => "whole",
            Outcome::StoodIn(_) => "stood in",
            Outcome::Feedback(_, None) => "round everywhere",
            Outcome::Feedback(_, Some(SettingsRef::Section(_))) => "round in a section",
            Outcome::Feedback(_, Some(SettingsRef::Instance(_))) => "round in an instance",
        };
        *seen.entry(kind).or_insert(0) += 1;
    }
    // Each way a song comes out is drawn often enough to be tried.
    let round = [
        "round everywhere",
        "round in a section",
        "round in an instance",
    ];
    for kind in ["whole", "stood in"].into_iter().chain(round) {
        assert!(seen.get(kind).copied().unwrap_or(0) >= 100, "{seen:?}");
    }
}
