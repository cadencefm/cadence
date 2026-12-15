//! What checking the sections and instances of a project costs, counted as the nodes
//! read otherwise than the song, and what it finds, against brute force.

use super::*;
use crate::arrangement::section::{Instance, Section, SectionName, Settings, StandIn, StandIns};
use crate::arrangement::sheet::Sheet;
use crate::arrangement::Arrangement;
use crate::macros::{self, Binding, Macro, MacroSlot, Macros};
use crate::material::kind::ValueUnit;
use crate::material::node::{Body, Node, NodeName};
use crate::material::nodes::{Halt, Mistyped, Nodes, Reading, Readings};
use crate::material::transform::{NodeParam, Transform};
use crate::modulation::{self, Modulation, Modulations};
use crate::project::{Project, Refused, Tally};
use crate::song::Song;
use cadence_id::{id, InstanceId, ModulationId, SectionId};
use cadence_music::curve::{Point, ValueMode};
use cadence_music::tempo::BarCount;
use cadence_notation::name;
use cadence_sound::mixer::Mixer;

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
        Self::curve(id, 16)
    }

    fn curve(id: u64, period: u32) -> Node {
        let body = Body::Values {
            unit: ValueUnit::Normalized,
            period,
            mode: ValueMode::Hold,
            points: vec![Point {
                step: 0,
                value: 0.5,
            }],
        };
        Self::node(id, body)
    }

    fn phrase(id: u64, length_steps: u32) -> Node {
        let written = Default::default();
        let body = Body::Notes {
            length_steps,
            written,
        };
        Self::node(id, body)
    }

    /// Notes varied at [`VARIED`], which is inside `base` as drawn.
    fn varied(id: u64, base: u64) -> Node {
        let base = NodeId::new(base).unwrap();
        let changes = [(VARIED, &[][..])].into_iter().collect();
        Self::node(id, Body::Variation { base, changes })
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

    /// The work checking the project counts where its sections and instances read
    /// otherwise than the song.
    fn counted(self) -> Tally {
        let mut tally = Tally::default();
        self.project().checked(&mut tally).unwrap();
        tally
    }
}

const SHAPE: Chained = Chained {
    scopes: 8,
    chain: 8,
    inputs: 4,
    below: 4,
};

#[test]
fn each_section_and_instance_costs_what_it_reads_otherwise() {
    // Every stack reads what is stood in for, and each is resolved again once, however
    // many times it reads it; nothing below what stands in is walked, since nothing
    // beneath it is stood in for anywhere; and sections and instances that read alike
    // are checked once.
    let counted = SHAPE.counted().readings;
    let read = |counted: Readings| (counted.of(Reading::Node), counted.of(Reading::Followed));
    assert_eq!(read(counted), (100, 0));
    let deeper = Chained { below: 16, ..SHAPE };
    let more = Chained {
        scopes: 16,
        ..SHAPE
    };
    let longer = Chained { chain: 16, ..SHAPE };
    let wider = Chained { inputs: 8, ..SHAPE };
    for shape in [deeper, more, longer, wider] {
        assert_eq!(read(shape.counted().readings), read(counted));
    }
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

    /// Stand-ins of up to two pairs among the drawn nodes, most often of one kind and not
    /// built from what they stand in for, now and then naming one that is not there, the
    /// last given for a node kept.
    fn stand_ins(&mut self, nodes: &[Node], yields: &[Yields]) -> Settings {
        let count = yields.len() as u64;
        let reads = |reader: u64, read: u64| {
            let mut pending = vec![reader];
            while let Some(at) = pending.pop() {
                if at == read {
                    return true;
                }
                let inputs = nodes[at as usize - 1].body().inputs();
                pending.extend(inputs.map(NodeId::get));
            }
            false
        };
        let pairs = (0..self.below(3)).filter_map(|_| {
            let node = 1 + self.below(count);
            let curve = yields[node as usize - 1] == Yields::Curve;
            let of_kind = |at: &u64| (yields[*at as usize - 1] == Yields::Curve) == curve;
            let alike: Vec<u64> = (1..=count).filter(of_kind).collect();
            let apart = alike.iter().copied().filter(|at| !reads(*at, node));
            let apart: Vec<u64> = apart.collect();
            let stand_in = match self.below(8) {
                0 => 1 + self.below(count),
                1 => alike[self.below(alike.len() as u64) as usize],
                _ if apart.is_empty() => alike[self.below(alike.len() as u64) as usize],
                _ => apart[self.below(apart.len() as u64) as usize],
            };
            let missing = |drawn: &mut Self, id| match drawn.one_in(48) {
                true => NodeId::new(MISSING),
                false => NodeId::new(id),
            };
            StandIn::new(missing(self, node)?, missing(self, stand_in)?).ok()
        });
        Settings {
            stand_ins: pairs.collect(),
            ..Settings::default()
        }
    }

    /// One of the drawn nodes before `id` that yields notes, or a curve.
    fn earlier(&mut self, yields: &[Yields], id: u64, wanted: Yields) -> Option<u64> {
        let of = (1..id).filter(|earlier| yields[*earlier as usize - 1] == wanted);
        let of: Vec<u64> = of.collect();
        (!of.is_empty()).then(|| of[self.below(of.len() as u64) as usize])
    }

    /// The parts of a song: its nodes, its modulations and macros, its sections and its
    /// instances, a bar each one after another. Its nodes are curves and phrases, and
    /// what reads them: shifts, joins, reversals, transpositions and variations. Now and
    /// then it has a column of reversals as tall as a node may be over its first curve,
    /// or a section stands its first curve in through a chain of stand-ins about as long
    /// as one may be.
    fn song(&mut self) -> (Vec<Node>, Modulations, Macros, Vec<Section>, Vec<Instance>) {
        let count = 3 + self.below(6);
        let mut nodes = Vec::new();
        let mut yields = Vec::new();
        let mut shifts = Vec::new();
        for id in 1..=count {
            let made = match id {
                1 => (Chained::share(id), Yields::Curve),
                _ if self.one_in(3) => match self.below(4) {
                    0 => (Chained::share(id), Yields::Curve),
                    1 => (Chained::curve(id, 8), Yields::Curve),
                    _ => {
                        let length = 8 << self.below(2);
                        (Chained::phrase(id, length), Yields::Notes(length))
                    }
                },
                _ => {
                    let wanted = match self.one_in(4) {
                        true => Yields::Notes(0),
                        false => Yields::Curve,
                    };
                    let main = match wanted {
                        Yields::Curve => self.earlier(&yields, id, Yields::Curve),
                        Yields::Notes(_) => {
                            let phrases = (1..id)
                                .filter(|at| matches!(yields[*at as usize - 1], Yields::Notes(_)));
                            let phrases: Vec<u64> = phrases.collect();
                            (!phrases.is_empty())
                                .then(|| phrases[self.below(phrases.len() as u64) as usize])
                        }
                    };
                    let main = main.unwrap_or(1);
                    let of = yields[main as usize - 1];
                    match self.below(5) {
                        0 => {
                            shifts.push(id);
                            let shift = Transform::Shift { steps: 0 };
                            (Chained::applied(id, shift, main, Vec::new()), of)
                        }
                        1 => {
                            let sides = (0..self.below(3))
                                .filter_map(|_| self.earlier(&yields, id, of))
                                .collect();
                            (Chained::applied(id, Transform::Concat, main, sides), of)
                        }
                        2 => match of {
                            Yields::Notes(length) if length > VARIED => {
                                (Chained::varied(id, main), of)
                            }
                            _ => (
                                Chained::applied(id, Transform::Reverse, main, Vec::new()),
                                of,
                            ),
                        },
                        3 => match of {
                            Yields::Notes(_) => {
                                let up = Transform::Transpose { semitones: 1 };
                                (Chained::applied(id, up, main, Vec::new()), of)
                            }
                            Yields::Curve => (
                                Chained::applied(id, Transform::Reverse, main, Vec::new()),
                                of,
                            ),
                        },
                        _ => (
                            Chained::applied(id, Transform::Reverse, main, Vec::new()),
                            of,
                        ),
                    }
                }
            };
            nodes.push(made.0);
            yields.push(made.1);
        }
        let column = self.one_in(8);
        if column {
            for height in 2..=32 {
                let below = match height {
                    2 => 1,
                    _ => COLUMN + height - 1,
                };
                let reversed = Chained::applied(COLUMN + height, Transform::Reverse, below, vec![]);
                nodes.push(reversed);
            }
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
            let Some(curve) = self.earlier(&yields, count + 1, Yields::Curve) else {
                continue;
            };
            let modulation = Modulation {
                id: ModulationId::new(number).unwrap(),
                name: name!("Move"),
                target,
                node: NodeId::new(curve).unwrap(),
            };
            // A target another modulation moves already is left to that one.
            let _ = modulations.apply(modulation::Edit::Add(modulation));
        }
        let mut sections: Vec<_> = (0..1 + self.below(2))
            .map(|index| Section {
                settings: self.stand_ins(&nodes[..count as usize], &yields),
                ..Section::new(
                    SectionId::new(1 + index).unwrap(),
                    SectionName::new(&format!("S{index}")).unwrap(),
                    16,
                )
            })
            .collect();
        // Where the column is, a section may stand a curve built of others in for the
        // first, which is too tall under it.
        let built = (2..=count).filter(|at| yields[*at as usize - 1] == Yields::Curve);
        let built: Vec<u64> = built
            .filter(|at| !nodes[*at as usize - 1].body().is_source())
            .collect();
        if column && !built.is_empty() && self.one_in(2) {
            let taller = built[self.below(built.len() as u64) as usize];
            let pair = StandIn::new(NodeId::new(1).unwrap(), NodeId::new(taller).unwrap());
            let at = self.below(sections.len() as u64) as usize;
            let settings = &mut sections[at].settings;
            let pairs = settings
                .stand_ins
                .iter()
                .map(|(node, by)| StandIn::new(node, by));
            let pairs: Vec<_> = pairs.chain([pair]).map(Result::unwrap).collect();
            settings.stand_ins = pairs.into_iter().collect();
        }
        // Where a phrase is varied, a section or an instance may stand a shorter one in
        // for it, which the variation reaches past the end of.
        let varied = (1..=count)
            .filter(|at| matches!(nodes[*at as usize - 1].body(), Body::Variation { .. }));
        let varied: Vec<u64> = varied.collect();
        let short: Vec<u64> = (1..=count)
            .filter(|at| yields[*at as usize - 1] == Yields::Notes(8))
            .collect();
        if !varied.is_empty() && !short.is_empty() && self.one_in(2) {
            let variation = varied[self.below(varied.len() as u64) as usize];
            let Body::Variation { base, .. } = nodes[variation as usize - 1].body() else {
                unreachable!("a variation");
            };
            let shorter = short[self.below(short.len() as u64) as usize];
            let pair = StandIn::new(*base, NodeId::new(shorter).unwrap());
            let at = self.below(sections.len() as u64) as usize;
            let settings = &mut sections[at].settings;
            let pairs = settings
                .stand_ins
                .iter()
                .map(|(node, by)| StandIn::new(node, by));
            let pairs: Vec<_> = pairs.chain([pair]).map(Result::unwrap).collect();
            settings.stand_ins = pairs.into_iter().collect();
        }
        if self.one_in(24) {
            let links = 31 + self.below(3);
            let link = |at: u64| match at {
                0 => 1,
                _ => CHAIN + at,
            };
            nodes.extend((1..=links).map(|at| Chained::share(link(at))));
            let chained = (0..links).map(|at| (link(at), link(at + 1)));
            let pairs = chained.map(|(node, by)| {
                let (node, by) = (NodeId::new(node).unwrap(), NodeId::new(by).unwrap());
                StandIn::new(node, by).unwrap()
            });
            let at = self.below(sections.len() as u64) as usize;
            sections[at].settings.stand_ins = pairs.collect();
        }
        let held = sections.len() as u64;
        let instances = (0..self.below(5))
            .map(|index| Instance {
                settings: self.stand_ins(&nodes[..count as usize], &yields),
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

/// What a drawn node yields: a curve, or notes, with how long a phrase they are as
/// drawn where the node is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Yields {
    Curve,
    Notes(u32),
}

/// A node no drawn song holds.
const MISSING: u64 = 999;
/// Where the nodes of a column of reversals are numbered from.
const COLUMN: u64 = 100;
/// Where the nodes of a long chain of stand-ins are numbered from.
const CHAIN: u64 = 200;
/// The step a variation changes, past the end of a phrase as short as one may be drawn.
const VARIED: u32 = 12;

/// How a project of these parts comes out: whole, or refused for a stand-in naming a node
/// that is not there or of another kind, for a section or an instance whose chain of
/// stand-ins comes round or runs too long, or where some node read does not resolve,
/// or for a modulation that comes round to what it moves, everywhere or only in one of
/// them.
#[derive(Debug, PartialEq)]
enum Outcome {
    Whole,
    NoNode(NodeId),
    StandIn(SettingsRef),
    Chain(SettingsRef),
    Unresolved(SettingsRef),
    Feedback(ModulationId, Option<SettingsRef>),
}

/// The node read in place of each node where `hop` gives what stands in for a node
/// directly, each chain followed step by step; none where a chain comes back to a node
/// on it or runs to more than 32 stand-ins.
fn followed(
    nodes: &[NodeId],
    hop: &dyn Fn(NodeId) -> Option<NodeId>,
) -> Option<HashMap<NodeId, NodeId>> {
    let mut read = HashMap::new();
    for &node in nodes {
        let mut passed = vec![node];
        let mut at = node;
        while let Some(next) = hop(at) {
            if passed.contains(&next) || passed.len() > 32 {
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

/// What a whole project of these parts is, worked out by brute force: each pair of a
/// section's or an instance's own looked up, each chain followed step by step, every
/// node not stood in for there resolved on its own as it is read there, and each
/// modulation asked whether its curve reaches what it moves.
fn outcome(project_parts: &Parts<'_>, sections: &[Section], instances: &[Instance]) -> Outcome {
    let graph = project_parts.nodes;
    let nodes: Vec<NodeId> = graph.iter().map(|node| node.id()).collect();
    let inputs = |node: NodeId| -> Vec<NodeId> {
        let held = graph.get(node).unwrap();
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
    // play, with its own pairs and what stands in for a node there directly.
    type Hop<'a> = Box<dyn Fn(NodeId) -> Option<NodeId> + 'a>;
    let mut scopes: Vec<(SettingsRef, &StandIns, Hop<'_>)> = Vec::new();
    for held in sections {
        let at = SettingsRef::Section(held.id);
        let own = &held.settings.stand_ins;
        scopes.push((at, own, Box::new(move |node| own.get(node))));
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
        let hop = Box::new(move |node| own.get(node).or(shared.get(node)));
        scopes.push((at, own, hop));
    }
    // Every place's own pairs are looked at before anything is worked out from any.
    let kind = |node: NodeId| graph.resolve(node).ok().map(|resolved| resolved.kind);
    for (at, own, _) in &scopes {
        for (node, stand_in) in own.iter() {
            match (kind(node), kind(stand_in)) {
                (None, _) => return Outcome::NoNode(node),
                (_, None) => return Outcome::NoNode(stand_in),
                (Some(of), Some(by)) if of != by => return Outcome::StandIn(*at),
                _ => {}
            }
        }
    }
    let mut read_in = Vec::new();
    for (at, _, hop) in &scopes {
        let Some(read) = followed(&nodes, hop) else {
            return Outcome::Chain(*at);
        };
        let unread = |node: &NodeId| read[node] == *node;
        let mut read_there = nodes.iter().filter(|node| unread(node));
        if read_there.any(|&node| graph.resolve_where(node, hop).is_err()) {
            return Outcome::Unresolved(*at);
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
    let mut whys = HashMap::new();
    for _ in 0..24_000 {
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

        // What each section and instance reads in place of each node it names: every
        // node of the song, and every node it stands in for, there or not.
        let ids: Vec<NodeId> = nodes.iter().map(|node| node.id()).collect();
        let agrees = |replacements: Result<Replacements, Halt>,
                      stood_in: &mut dyn Iterator<Item = NodeId>,
                      hop: &dyn Fn(_) -> _| {
            let mut named = ids.clone();
            named.extend(stood_in);
            match (replacements, followed(&named, hop)) {
                (Ok(replacements), Some(read)) => named
                    .iter()
                    .all(|&node| replacements.get(node).unwrap_or(node) == read[&node]),
                (Err(_), None) => true,
                _ => false,
            }
        };
        for section in arrangement.sections() {
            let stand_ins = &section.settings.stand_ins;
            let replacements = stand_ins.replacements(&mut Readings::new(usize::MAX));
            let stood_in = &mut stand_ins.iter().map(|(node, _)| node);
            let hop = |node| stand_ins.get(node);
            assert!(agrees(replacements, stood_in, &hop), "{section:?}");
        }
        for placed in arrangement.form() {
            let replacements = placed.replacements(&mut Readings::new(usize::MAX));
            let own = placed.instance.settings.stand_ins.iter();
            let shared = placed.section.settings.stand_ins.iter();
            let stood_in = &mut own.chain(shared).map(|(node, _)| node);
            let hop = |node| placed.stand_in(node);
            assert!(agrees(replacements, stood_in, &hop), "{placed:?}");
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
        let made_why = match &made {
            Err(Refused::StoodIn { why, .. }) => Some(match why {
                Mistyped::Cycle(_) => "cycle",
                Mistyped::LongChain => "long chain",
                Mistyped::TooDeep => "too deep",
                Mistyped::StepOutside { .. } => "step outside",
                _ => "otherwise",
            }),
            _ => None,
        };
        let found = match made {
            Ok(_) => Outcome::Whole,
            Err(Refused::NoNode(node)) => Outcome::NoNode(node),
            Err(Refused::StandIn { at, .. }) => Outcome::StandIn(at),
            Err(Refused::StoodIn {
                at,
                why: Mistyped::Cycle(_) | Mistyped::LongChain,
            }) if expected == Outcome::Chain(at) => Outcome::Chain(at),
            Err(Refused::StoodIn { at, .. }) => Outcome::Unresolved(at),
            Err(Refused::Feedback { modulation, at }) => Outcome::Feedback(modulation, at),
            Err(refused) => panic!("a drawn song is refused otherwise: {refused:?}"),
        };
        assert_eq!(
            found, expected,
            "{nodes:?} {modulations:?} {macros:?} {arrangement:?}"
        );
        let kind = match expected {
            Outcome::Whole => "whole",
            Outcome::NoNode(_) => "no node",
            Outcome::StandIn(_) => "of another kind",
            Outcome::Chain(_) => "a chain round or too long",
            Outcome::Unresolved(_) => "unresolved",
            Outcome::Feedback(_, None) => "round everywhere",
            Outcome::Feedback(_, Some(SettingsRef::Section(_))) => "round in a section",
            Outcome::Feedback(_, Some(SettingsRef::Instance(_))) => "round in an instance",
        };
        *seen.entry(kind).or_insert(0) += 1;
        if let Some(why) = made_why {
            *whys.entry(why).or_insert(0) += 1;
        }
    }
    // Each way a song comes out is drawn often enough to be tried.
    let ways = [
        "whole",
        "no node",
        "of another kind",
        "a chain round or too long",
        "unresolved",
        "round everywhere",
        "round in a section",
        "round in an instance",
    ];
    for way in ways {
        assert!(
            seen.get(way).copied().unwrap_or(0) >= 100,
            "{seen:?} {whys:?}"
        );
    }
    // And each way a node read there does not resolve, or a chain is refused.
    for why in ["cycle", "long chain", "too deep", "step outside"] {
        assert!(whys.get(why).copied().unwrap_or(0) >= 20, "{whys:?}");
    }
}
