//! Where in a file something is, named while it is read.

use cadence_model::store::{Fault, Kind, Place, Step, Why};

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

    /// What `then` makes of the place reached from here by `keys`, one under another.
    pub(crate) fn under<T>(&self, keys: &[&str], then: impl FnOnce(&At<'_>) -> T) -> T {
        match keys.split_first() {
            None => then(self),
            Some((key, rest)) => self.key(key).under(rest, then),
        }
    }

    /// Something wrong here.
    pub(crate) fn fault(&self, why: impl Into<Why>) -> Fault {
        Fault {
            at: self.place(),
            why: why.into(),
        }
    }

    /// The place this is, from the root.
    pub(crate) fn place(&self) -> Place {
        let mut steps = Vec::new();
        let mut at = Some(self);
        while let Some(here) = at {
            match here.part {
                Part::Root => {}
                Part::Key(key) => steps.push(Step::Key(key.into())),
                Part::Index(index) => steps.push(Step::Index(index)),
            }
            at = here.under;
        }
        steps.into_iter().rev().collect()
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

/// A place written as a path from the root, `mixer.racks[2].chain[0]`, for tests to
/// say where they expect a fault.
#[cfg(test)]
pub(crate) fn dotted(place: &Place) -> String {
    let mut written = String::new();
    for step in place.steps() {
        match step {
            Step::Key(key) if written.is_empty() => written.push_str(key),
            Step::Key(key) => written.push_str(&format!(".{key}")),
            Step::Index(index) => written.push_str(&format!("[{index}]")),
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_the_path_to_it_from_the_root() {
        let root = At::ROOT;
        assert_eq!(root.place(), Place::default());
        let mixer = root.key("mixer");
        let racks = mixer.key("racks");
        let rack = racks.index(2);
        let chain = rack.key("chain");
        let steps = [
            Step::Key("mixer".into()),
            Step::Key("racks".into()),
            Step::Index(2),
            Step::Key("chain".into()),
            Step::Index(0),
        ];
        assert_eq!(chain.index(0).place(), steps.into_iter().collect());
        assert_eq!(dotted(&chain.index(0).place()), "mixer.racks[2].chain[0]");
        let fault = rack.fault(Kind::Key);
        assert_eq!(
            (dotted(&fault.at).as_str(), fault.why),
            ("mixer.racks[2]", Why::Not(Kind::Key))
        );
    }
}
