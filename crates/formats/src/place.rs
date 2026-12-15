//! Where in a file something is, named while it is read.

use cadence_model::store::{Fault, Kind, Why};
use std::fmt;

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
