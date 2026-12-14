//! Small songs for the tests of this crate: nodes given by number, and nothing else
//! unless a test adds it.

use cadence_id::NodeId;
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node, NodeName};
use cadence_model::material::nodes;
use cadence_model::material::transform::Transform;
use cadence_model::project::{Edit, Project};
use cadence_model::song;
use cadence_music::curve::{Point, ValueMode};
use cadence_music::key::Key;
use cadence_music::note::{Note, NoteGate, Offset, Tone, Velocity};
use cadence_music::pitch::Pitch;
use cadence_music::scale::Scale;
use cadence_notation::name;
use cadence_notation::note::MidiNote;

pub fn n(number: u64) -> NodeId {
    NodeId::new(number).expect("a node of a test is numbered from one")
}

/// The edit that adds a node under a number.
pub fn node(number: u64, body: Body) -> Edit {
    let name = NodeName::new(&format!("node {number}")).expect("a short name");
    let node = Node::new(n(number), Some(name), body).expect("a well-formed node");
    nodes::Edit::Add(node).into()
}

/// A song in C major from middle C with these nodes, added in the order given: its
/// first degree is note 60, its second 62 and its third 64.
pub fn song(nodes: impl IntoIterator<Item = (u64, Body)>) -> Project {
    let key = Key::new(MidiNote::nearest(60), Scale::MAJOR);
    let key = std::iter::once(Edit::Song(song::Edit::Key(key)));
    let edits = nodes.into_iter().map(|(number, body)| node(number, body));
    let made = Project::titled(name!("Test")).edited(key.chain(edits));
    made.expect("the nodes of a test hold together")
}

/// A degree at the start of its step, three quarters of a step long.
pub fn degree(number: i16) -> Note {
    Note::degree(number)
}

/// The same note elsewhere in its step.
pub fn at(note: Note, offset: f32) -> Note {
    Note {
        offset: Offset::new(offset).expect("an offset within a step"),
        ..note
    }
}

/// A fixed note at the start of its step.
pub fn fixed(number: u8) -> Note {
    Note::of(Pitch::Midi(MidiNote::new(number).expect("a note")))
}

/// A degree held for so many steps.
pub fn held_for(number: i16, steps: f32) -> Note {
    Note::new(Tone {
        pitch: Pitch::degree(number),
        velocity: Velocity::DEFAULT,
        gate: NoteGate::new(steps).expect("a gate"),
    })
}

pub fn notes(length: u32, written: &[(u32, Note)]) -> Body {
    Body::Notes {
        length_steps: length,
        written: written.iter().copied().collect(),
    }
}

/// A rhythm drawn out: `x` for a hit and anything else for none.
pub fn rhythm(drawn: &str) -> Body {
    Body::Rhythm {
        steps: drawn.chars().map(|step| step == 'x').collect(),
    }
}

pub fn curve(unit: ValueUnit, mode: ValueMode, period: u32, points: &[(u32, f32)]) -> Body {
    let points = points.iter().map(|&(step, value)| Point { step, value });
    Body::Values {
        unit,
        period,
        mode,
        points: points.collect(),
    }
}

pub fn stage(transform: Transform, main: u64, sides: &[u64]) -> Body {
    Body::Apply {
        transform,
        bypassed: false,
        main: n(main),
        sides: sides.iter().map(|&side| n(side)).collect(),
    }
}
