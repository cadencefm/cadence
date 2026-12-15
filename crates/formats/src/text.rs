//! Values that are right or wrong on their own: an identity, a name, a choice, and
//! whatever has one way it is written as text. A structure of a file holds each as it
//! is written, and each is checked as it is read from its place, where a fault in it
//! is found.

use crate::place::{a, At, Placed};
use cadence_id::Identity;
use cadence_model::store::{Fault, Kind};
use cadence_music::time::TimeSignature;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::name::{Name, NameError};
use cadence_sound::filter_grooves::BankFingerprint;
use serde::de::{Deserialize, Deserializer};
use serde::ser::{Serialize, Serializer};
use std::fmt::Display;
use std::marker::PhantomData;
use std::str::FromStr;

/// An identity, written as its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Id<I> {
    number: u64,
    identity: PhantomData<I>,
}

impl<I: Identity> From<I> for Id<I>
where
    I::Number: Into<u64>,
{
    fn from(identity: I) -> Self {
        Self {
            number: identity.number().into(),
            identity: PhantomData,
        }
    }
}

impl<I: Identity> Id<I>
where
    I::Number: TryFrom<u64>,
{
    /// The identity written here: a number above zero, no wider than its kind's.
    pub(crate) fn read(&self, at: &At<'_>) -> Result<I, Fault> {
        let number = I::Number::try_from(self.number).ok();
        a(Kind::Identity, number.and_then(I::numbered), at)
    }
}

impl<I> Serialize for Id<I> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.number.serialize(serializer)
    }
}

impl<'de, I> Deserialize<'de> for Id<I> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = u64::deserialize(deserializer)?;
        Ok(Self {
            number,
            identity: PhantomData,
        })
    }
}

/// The identities of a list, as a file writes them.
pub(crate) fn ids<I: Identity>(of: impl IntoIterator<Item = I>) -> Vec<Id<I>>
where
    I::Number: Into<u64>,
{
    of.into_iter().map(Id::from).collect()
}

/// The identities a list of them writes, each at its place.
pub(crate) fn read_ids<I: Identity>(ids: &[Id<I>], at: &At<'_>) -> Result<Vec<I>, Fault>
where
    I::Number: TryFrom<u64>,
{
    at.each(ids, Id::read)
}

/// A name, written as its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Text<const MAX: usize>(String);

impl<const MAX: usize> Text<MAX> {
    /// The name written here, as itself. A name holds nothing a person does not see,
    /// and space around it is not seen: text with space around it is a name only once
    /// it is trimmed, and a file writes a name as it is.
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Name<MAX>, Fault> {
        let name = Name::new(&self.0).at(at)?;
        if name.as_str() != self.0 {
            return Err(at.fault(NameError::Unseen));
        }
        Ok(name)
    }
}

impl<const MAX: usize> From<&Name<MAX>> for Text<MAX> {
    fn from(name: &Name<MAX>) -> Self {
        Self(name.as_str().to_owned())
    }
}

impl<const MAX: usize> Serialize for Text<MAX> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de, const MAX: usize> Deserialize<'de> for Text<MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self)
    }
}

/// One of a closed set of choices, written as the name it is kept under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice<C> {
    name: String,
    choice: PhantomData<C>,
}

impl<C: ChoiceEnum> From<C> for Choice<C> {
    fn from(choice: C) -> Self {
        Self {
            name: choice.slug().to_owned(),
            choice: PhantomData,
        }
    }
}

impl<C: ChoiceEnum> Choice<C> {
    /// The choice written here, under its own name and no other spelling.
    pub(crate) fn read(&self, at: &At<'_>) -> Result<C, Fault> {
        a(Kind::Choice, C::kept_as(&self.name), at)
    }
}

impl<C> Serialize for Choice<C> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name)
    }
}

impl<'de, C> Deserialize<'de> for Choice<C> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(Self {
            name,
            choice: PhantomData,
        })
    }
}

/// A value that has one way it is written as text, and the kind it is.
pub(crate) trait OneForm: FromStr + Display {
    const KIND: Kind;
}

impl OneForm for TimeSignature {
    const KIND: Kind = Kind::Meter;
}

impl OneForm for BankFingerprint {
    const KIND: Kind = Kind::Fingerprint;
}

/// A value that has one way it is written as text, written that way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Written<T> {
    text: String,
    value: PhantomData<T>,
}

impl<T: OneForm> From<T> for Written<T> {
    fn from(value: T) -> Self {
        Self {
            text: value.to_string(),
            value: PhantomData,
        }
    }
}

impl<T: OneForm> Written<T> {
    /// The value written here in its one way. Another spelling that would be
    /// understood from a person is not one a file holds.
    pub(crate) fn read(&self, at: &At<'_>) -> Result<T, Fault> {
        let value = self.text.parse::<T>().ok();
        let value = value.filter(|value| value.to_string() == self.text);
        a(T::KIND, value, at)
    }
}

impl<T> Serialize for Written<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de, T> Deserialize<'de> for Written<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(Self {
            text,
            value: PhantomData,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::{ModuleId, RackId};
    use cadence_model::store::Why;
    use cadence_music::time::EndRule;

    fn read<'a, T: Deserialize<'a>>(json: &'a str) -> T {
        serde_json::from_str(json).unwrap()
    }

    fn why<T>(read: Result<T, Fault>) -> Option<Why> {
        read.err().map(|fault| fault.why)
    }

    #[test]
    fn an_identity_is_its_number_above_zero_and_no_wider_than_its_kinds() {
        let rack = RackId::new(7).unwrap();
        assert_eq!(serde_json::to_string(&Id::from(rack)).unwrap(), "7");
        assert_eq!(read::<Id<RackId>>("7").read(&At::ROOT), Ok(rack));
        let zero = read::<Id<RackId>>("0").read(&At::ROOT);
        assert_eq!(why(zero), Some(Why::Not(Kind::Identity)));
        let wide = read::<Id<ModuleId>>("65537").read(&At::ROOT);
        assert_eq!(why(wide), Some(Why::Not(Kind::Identity)));
    }

    #[test]
    fn a_name_is_its_text_and_is_refused_as_a_name_is() {
        let name = Name::<8>::new("Kick").unwrap();
        assert_eq!(
            serde_json::to_string(&Text::from(&name)).unwrap(),
            "\"Kick\""
        );
        assert_eq!(read::<Text<8>>("\"Kick\"").read(&At::ROOT), Ok(name));
        let blank = read::<Text<8>>("\"  \"").read(&At::ROOT);
        assert_eq!(why(blank), Some(Why::Name(NameError::Empty)));
        let long = read::<Text<8>>("\"far too long a name\"").read(&At::ROOT);
        assert_eq!(why(long), Some(Why::Name(NameError::TooLong { most: 8 })));
        for padded in ["\" Kick\"", "\"Kick \"", "\"Kick\\n\"", "\"\\tKick\""] {
            let read = read::<Text<8>>(padded).read(&At::ROOT);
            assert_eq!(why(read), Some(Why::Name(NameError::Unseen)), "{padded}");
        }
    }

    #[test]
    fn a_choice_is_the_name_it_is_kept_under_and_no_other_spelling() {
        let end = Choice::from(EndRule::Stop);
        assert_eq!(serde_json::to_string(&end).unwrap(), "\"stop\"");
        assert_eq!(
            read::<Choice<EndRule>>("\"stop\"").read(&At::ROOT),
            Ok(EndRule::Stop)
        );
        let other = read::<Choice<EndRule>>("\"Stop\"").read(&At::ROOT);
        assert_eq!(why(other), Some(Why::Not(Kind::Choice)));
    }

    #[test]
    fn what_has_one_text_form_is_written_in_it() {
        let meter = TimeSignature::new(6, 8).unwrap();
        let written = Written::from(meter);
        assert_eq!(serde_json::to_string(&written).unwrap(), "\"6/8\"");
        assert_eq!(
            read::<Written<TimeSignature>>("\"6/8\"").read(&At::ROOT),
            Ok(meter)
        );
        let wrong = read::<Written<TimeSignature>>("\"6/7\"").read(&At::ROOT);
        assert_eq!(why(wrong), Some(Why::Not(Kind::Meter)));
        // A spelling a person might be understood by is not how a file writes it.
        let spaced = read::<Written<TimeSignature>>("\" 6/8\"").read(&At::ROOT);
        assert_eq!(why(spaced), Some(Why::Not(Kind::Meter)));
    }
}
