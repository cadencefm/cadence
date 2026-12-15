//! What is wrong with a file that was not read as what it should hold, and where in it.

use crate::arrangement::item::Misplaced;
use crate::arrangement::section;
use crate::groove_bank::Unreferable;
use crate::macros::Unbindable;
use crate::material::node::Malformed;
use crate::project::Refused;
use crate::{arrangement, macros, material::nodes, modulation, song};
use cadence_notation::name::NameError;
use cadence_notation::spec::Refusal;
use cadence_sound::instrument::{self, graph};
use cadence_sound::param::{ParamError, Unfit};
use cadence_sound::{filter_grooves, mixer};

/// Why a file was not read as the value it should hold: where in it, and what is wrong
/// there. It carries the facts; whoever shows it to a person chooses the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub at: Place,
    pub why: Why,
}

/// Where a value is in a file: the path of keys and of entries of lists that leads to
/// it from the file's root, outermost first. No step at all is the file as a whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Place(Vec<Step>);

/// One step of the path to a [`Place`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// What is written under a key of a structure.
    Key(Box<str>),
    /// An entry of a list, counted from zero.
    Index(usize),
}

impl Place {
    /// The steps from the root, outermost first.
    pub fn steps(&self) -> &[Step] {
        &self.0
    }
}

impl FromIterator<Step> for Place {
    fn from_iter<I: IntoIterator<Item = Step>>(steps: I) -> Self {
        Self(steps.into_iter().collect())
    }
}

/// What is wrong at a place in a file.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// Text that is not JSON at all: the line and the column where the JSON reader
    /// stopped, and why it stopped. Both count from one, and a column counts the bytes
    /// of its line up to where the reader stopped, not its characters.
    NotJson {
        line: usize,
        column: usize,
        stopped: Unparsed,
    },
    /// A file in another version of its format than the one that is read.
    Version(u32),
    /// Nothing is written where the format holds something.
    Missing,
    /// Something is written where the format holds nothing: under a key no structure
    /// of its kind has, or one only another kind of it has.
    Unknown,
    /// Something written a second time where each is written once: a key, a step, a
    /// stand-in, a pin, a binding.
    Twice,
    /// A value that is not of the kind its place holds.
    Not(Kind),
    /// Text that is not a name of the kind its place holds.
    Name(NameError),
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
    /// Something a section or an instance may not set: a node stood in for by itself.
    Settings(section::Refused),
    /// Parts that are each well formed and do not make a project together: what the
    /// project, or the part of it that owns them, refused.
    Project(Refused),
}

/// Why the JSON reader stopped reading text that is not JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unparsed {
    /// The text ended before the value it began was whole.
    Ended,
    /// The text holds what JSON does not: a character no value starts with or goes on
    /// with, a number past the range of an `f64` (`1e400`), or text that escapes half of
    /// a character (`"\ud800"`).
    Invalid,
}

/// The kind of value a place in a file holds, where what is written there is not one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `true` or `false`.
    Switch,
    /// A number of the sign, the width and the wholeness its place holds.
    Number,
    /// Text.
    Text,
    /// A list.
    List,
    /// A structure: values under keys.
    Structure,
    /// One of a closed set of choices, by the name it is kept under, with what it holds
    /// when it holds anything.
    Choice,
    /// An identity: a whole number above zero, no wider than its kind's.
    Identity,
    /// A meter, written as its beats over the note that counts them.
    Meter,
    /// What a groove bank held, as its fingerprint is written.
    Fingerprint,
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
    NameError => |refused| Self::Name(refused),
    ParamError => |refused| Self::Param(refused),
    Refusal => |refusal| Self::Param(refusal.into()),
    Malformed => |malformed| Self::Node(malformed),
    graph::Refused => |refused| Self::Graph(refused),
    instrument::Refused => |refused| Self::Instrument(refused),
    Misplaced => |misplaced| Self::Item(misplaced),
    Unreferable => |unreferable| Self::GrooveBank(unreferable),
    filter_grooves::Refused => |refused| Self::Grooves(refused),
    Unbindable => |unbindable| Self::Binding(unbindable),
    section::Refused => |refused| Self::Settings(refused),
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
