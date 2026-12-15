//! What checking the sections and instances of a project costs, counted as the times a
//! stand-in is asked for: by the chains of stand-ins as they are worked out, by the
//! walk of the graph, and by the search for a modulation that comes round.

use super::*;
use crate::arrangement::section::{Instance, Section, SectionName, Settings, StandIn};
use crate::arrangement::sheet::Sheet;
use crate::arrangement::Arrangement;
use crate::macros::Macros;
use crate::material::kind::ValueUnit;
use crate::material::node::{Body, Node, NodeName};
use crate::material::nodes::Nodes;
use crate::material::transform::{NodeParam, Transform};
use crate::modulation::{self, Modulation, Modulations};
use crate::project::Project;
use crate::song::Song;
use cadence_id::{id, InstanceId, SectionId};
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
