//! What is wrong with a file that was not read as what it should hold, and where in it.

use crate::arrangement::item::Misplaced;
use crate::groove_bank::Unreferable;
use crate::macros::Unbindable;
use crate::material::node::Malformed;
use crate::project::Refused;
use crate::{arrangement, macros, material::nodes, modulation, song};
use cadence_notation::spec::Refusal;
use cadence_sound::instrument::{self, graph};
use cadence_sound::param::{ParamError, Unfit};
use cadence_sound::{filter_grooves, mixer};

/// Why a file was not read as the value it should hold: where in it, and what is wrong
/// there. It carries the facts; whoever shows it to a person chooses the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// The place, as a path from the file's root: `mixer.racks[2].strip.chain[0]`.
    /// Empty for the file as a whole.
    pub at: String,
    pub why: Why,
}

/// What is wrong at a place in a file.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// Not text of the shape its format has: something missing, something the format
    /// has no place for, or a value that is wrong on its own. `line` and `column`
    /// count from one, and `detail` is what the reader made of it.
    Shape {
        line: usize,
        column: usize,
        detail: String,
    },
    /// A file in another version of its format than the one that is read.
    Version(u32),
    /// A name that names nothing where it is written: a parameter its owner's table
    /// does not have.
    NoSuch(String),
    /// A number that is not a value of the kind its place holds.
    Not(Kind),
    /// A parameter its owner does not have, or a value its specification refuses.
    Param(ParamError),
    /// A node that is not well formed on its own.
    Node(Malformed),
    /// Modules and cables that do not make a zone's graph.
    Graph(graph::Refused),
    /// Zones and pins that do not make an instrument.
    Instrument(instrument::Refused),
    /// An item that cannot lie where it is written.
    Item(Misplaced),
    /// A groove bank named in a way a song may not name one.
    GrooveBank(Unreferable),
    /// Steps that do not make a groove, or grooves that do not make a bank.
    Grooves(filter_grooves::Refused),
    /// A macro bound to something a macro may not turn.
    Binding(Unbindable),
    /// Parts that are each well formed and do not make a project together: what the
    /// project, or the part of it that owns them, refused.
    Project(Refused),
}

/// What a file holds that is not a parameter and is not what its place takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A key of the keyboard, `0..=127`.
    Key,
    /// A range of keys or of velocities, from its low end up to its high one.
    Range,
    ChokeGroup,
    /// A degree of the scale with its accidental.
    Degree,
    Velocity,
    Gate,
    /// How far from its step a note sounds.
    Offset,
    Probability,
    Retrigger,
    /// The turns a note sounds on.
    Condition,
    /// The pitch of a tone: named both as a degree and as a key, or as neither, or a
    /// key with an accidental.
    Pitch,
    /// The tones of one note: none, or more than a note holds.
    Tones,
    /// The semitones of a scale.
    Scale,
    /// A song's length in bars.
    Bars,
    /// The slices marked in a sample.
    Slices,
    /// One of the slots a song has for macros.
    MacroSlot,
    /// One of the slots a groove bank has.
    GrooveSlot,
    /// How many steps of a groove fill a bar: 8, 16 or 32.
    StepsPerBar,
    /// Something written twice where each is written once: a step, a stand-in, a pin,
    /// a binding.
    Twice,
}

macro_rules! why_from {
    ($($from:ty => |$value:ident| $why:expr),+ $(,)?) => {
        $(impl From<$from> for Why {
            fn from($value: $from) -> Self {
                $why
            }
        })+
    };
}

why_from! {
    Kind => |kind| Self::Not(kind),
    ParamError => |refused| Self::Param(refused),
    Refusal => |refusal| Self::Param(refusal.into()),
    Malformed => |malformed| Self::Node(malformed),
    graph::Refused => |refused| Self::Graph(refused),
    instrument::Refused => |refused| Self::Instrument(refused),
    Misplaced => |misplaced| Self::Item(misplaced),
    Unreferable => |unreferable| Self::GrooveBank(unreferable),
    filter_grooves::Refused => |refused| Self::Grooves(refused),
    Unbindable => |unbindable| Self::Binding(unbindable),
    Refused => |refused| Self::Project(refused),
    song::Refused => |refused| Self::Project(refused.into()),
    nodes::Refused => |refused| Self::Project(refused.into()),
    mixer::Refused => |refused| Self::Project(refused.into()),
    arrangement::Refused => |refused| Self::Project(refused.into()),
    modulation::Refused => |refused| Self::Project(refused.into()),
    macros::Refused => |refused| Self::Project(refused.into()),
}

impl<P> From<Unfit<P>> for Why {
    fn from(unfit: Unfit<P>) -> Self {
        Self::Param(unfit.refusal.into())
    }
}
