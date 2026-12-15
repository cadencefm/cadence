//! What is wrong with a file, and where in it.

use cadence_model::arrangement::item::Misplaced;
use cadence_model::groove_bank::Unreferable;
use cadence_model::macros::Unbindable;
use cadence_model::material::node::Malformed;
use cadence_model::project::Refused;
use cadence_model::{arrangement, macros, material::nodes, modulation, song};
use cadence_notation::spec::Refusal;
use cadence_sound::instrument::{self, graph};
use cadence_sound::mixer;
use cadence_sound::param::{ParamError, Unfit};
use std::fmt;

/// Why bytes were not read as the value they should hold: where in the file, and what
/// is wrong there. It carries the facts; whoever shows it to a person chooses the
/// words.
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
    /// Not JSON, or not JSON of this format's shape: something missing, something the
    /// format has no place for, or a value that is wrong on its own. `line` and
    /// `column` count from one, and `detail` is what the parser made of it.
    Shape {
        line: usize,
        column: usize,
        detail: String,
    },
    /// A file of another version of the format than the one this crate reads.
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

/// A place in a file being read. Places are named on the way down and written out
/// only when something is wrong at one.
#[derive(Clone, Copy)]
pub(crate) struct At<'a> {
    under: Option<&'a At<'a>>,
    part: Part<'a>,
}

#[derive(Clone, Copy)]
enum Part<'a> {
    Root,
    Key(&'a str),
    Index(usize),
}

impl<'a> At<'a> {
    /// The file as a whole.
    pub(crate) const ROOT: At<'static> = At {
        under: None,
        part: Part::Root,
    };

    /// What is written under `key` here.
    pub(crate) const fn key(&'a self, key: &'a str) -> At<'a> {
        At {
            under: Some(self),
            part: Part::Key(key),
        }
    }

    /// The entry at `index` of the list here.
    pub(crate) const fn index(&'a self, index: usize) -> At<'a> {
        At {
            under: Some(self),
            part: Part::Index(index),
        }
    }

    /// Something wrong here.
    pub(crate) fn fault(&self, why: impl Into<Why>) -> Fault {
        Fault {
            at: self.to_string(),
            why: why.into(),
        }
    }

    /// Every entry of the list here read by `read`, each at its own place.
    pub(crate) fn each<D, T>(
        &self,
        list: &[D],
        mut read: impl FnMut(&D, &At<'_>) -> Result<T, Fault>,
    ) -> Result<Vec<T>, Fault> {
        let entries = list.iter().enumerate();
        entries
            .map(|(index, entry)| read(entry, &self.index(index)))
            .collect()
    }
}

impl fmt::Display for At<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let under = self.under.filter(|under| !matches!(under.part, Part::Root));
        if let Some(under) = under {
            under.fmt(f)?;
        }
        match self.part {
            Part::Root => Ok(()),
            Part::Key(key) if under.is_some() => write!(f, ".{key}"),
            Part::Key(key) => f.write_str(key),
            Part::Index(index) => write!(f, "[{index}]"),
        }
    }
}

/// A result of an owner, as a fault at a place in the file.
pub(crate) trait Placed<T> {
    fn at(self, at: &At<'_>) -> Result<T, Fault>;
}

impl<T, E: Into<Why>> Placed<T> for Result<T, E> {
    fn at(self, at: &At<'_>) -> Result<T, Fault> {
        self.map_err(|why| at.fault(why))
    }
}

/// A number that is a value of `kind`, or a fault at a place in the file.
pub(crate) fn a<T>(kind: Kind, value: Option<T>, at: &At<'_>) -> Result<T, Fault> {
    value.ok_or_else(|| at.fault(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_written_as_a_path_from_the_root() {
        let root = At::ROOT;
        assert_eq!(root.to_string(), "");
        let mixer = root.key("mixer");
        let racks = mixer.key("racks");
        let rack = racks.index(2);
        let chain = rack.key("chain");
        assert_eq!(chain.index(0).to_string(), "mixer.racks[2].chain[0]");
        let fault = rack.fault(Kind::Key);
        assert_eq!(
            (fault.at.as_str(), fault.why),
            ("mixer.racks[2]", Why::Not(Kind::Key))
        );
    }
}
