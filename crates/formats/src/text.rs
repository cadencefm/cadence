//! Values that are right or wrong on their own, read as themselves: an identity, a
//! name, a choice, and whatever has one way it is written as text.

use cadence_id::Identity;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::name::Name;
use serde::de::{Deserialize, Deserializer, Error};
use serde::ser::{Serialize, Serializer};
use std::fmt::{self, Display};
use std::str::FromStr;

/// An identity, written as its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Id<I>(pub I);

impl<I: Identity> Serialize for Id<I>
where
    I::Number: Serialize,
{
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.number().serialize(serializer)
    }
}

impl<'de, I: Identity> Deserialize<'de> for Id<I>
where
    I::Number: Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = I::Number::deserialize(deserializer)?;
        let identity = I::numbered(number).ok_or_else(|| D::Error::custom(Zero))?;
        Ok(Self(identity))
    }
}

/// An identity written as zero.
struct Zero;

impl Display for Zero {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an identity is never zero")
    }
}

/// The identities of a list, as a file writes them.
pub(crate) fn ids<I: Copy>(of: impl IntoIterator<Item = I>) -> Vec<Id<I>> {
    of.into_iter().map(Id).collect()
}

/// A name, written as its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Text<const MAX: usize>(pub Name<MAX>);

impl<const MAX: usize> Serialize for Text<MAX> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

impl<'de, const MAX: usize> Deserialize<'de> for Text<MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Name::new(&text).map(Self).map_err(D::Error::custom)
    }
}

impl<const MAX: usize> From<&Name<MAX>> for Text<MAX> {
    fn from(name: &Name<MAX>) -> Self {
        Self(name.clone())
    }
}

/// One of a closed set of choices, written as the name it is kept under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice<C>(pub C);

impl<C: ChoiceEnum> Serialize for Choice<C> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.slug())
    }
}

impl<'de, C: ChoiceEnum> Deserialize<'de> for Choice<C> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        let slugs: Vec<&str> = C::ALL.iter().map(|choice| choice.slug()).collect();
        let choice = C::kept_as(&name).ok_or_else(|| D::Error::unknown_variant(&name, &[]));
        choice
            .map(Self)
            .map_err(|_: D::Error| D::Error::custom(NotOneOf(&name, &slugs)))
    }
}

/// A name that is none of a set of choices.
struct NotOneOf<'a>(&'a str, &'a [&'a str]);

impl Display for NotOneOf<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not one of {}", self.0, self.1.join(", "))
    }
}

/// A value that has one way it is written as text, written that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written<T>(pub T);

impl<T: Display> Serialize for Written<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de, T: FromStr + Display> Deserialize<'de> for Written<T>
where
    T::Err: Display,
{
    /// Reads the one way the value is written. Another spelling that would be
    /// understood from a person is not one a file holds.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value: T = text.parse().map_err(D::Error::custom)?;
        let written = value.to_string();
        if written == text {
            Ok(Self(value))
        } else {
            Err(D::Error::custom(format_args!(
                "`{text}` is written `{written}`"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::RackId;
    use cadence_music::time::{EndRule, TimeSignature};

    fn read<'a, T: Deserialize<'a>>(json: &'a str) -> Result<T, String> {
        serde_json::from_str(json).map_err(|error| error.to_string())
    }

    #[test]
    fn an_identity_is_its_number_and_never_zero() {
        let rack = Id(RackId::new(7).unwrap());
        assert_eq!(serde_json::to_string(&rack).unwrap(), "7");
        assert_eq!(read::<Id<RackId>>("7"), Ok(rack));
        let zero = read::<Id<RackId>>("0").unwrap_err();
        assert!(zero.starts_with("an identity is never zero"), "{zero}");
    }

    #[test]
    fn a_name_is_its_text_and_is_refused_as_a_name_is() {
        let name = Text::<8>(Name::new("Kick").unwrap());
        assert_eq!(serde_json::to_string(&name).unwrap(), "\"Kick\"");
        assert_eq!(read::<Text<8>>("\"Kick\""), Ok(name));
        assert!(read::<Text<8>>("\"\"").is_err());
        assert!(read::<Text<8>>("\"far too long a name\"").is_err());
    }

    #[test]
    fn a_choice_is_the_name_it_is_kept_under_and_no_other_spelling() {
        let end = Choice(EndRule::Stop);
        assert_eq!(serde_json::to_string(&end).unwrap(), "\"stop\"");
        assert_eq!(read::<Choice<EndRule>>("\"stop\""), Ok(end));
        let other = read::<Choice<EndRule>>("\"Stop\"").unwrap_err();
        assert!(
            other.starts_with("`Stop` is not one of loop, stop, continue"),
            "{other}"
        );
    }

    #[test]
    fn what_has_one_text_form_is_written_in_it() {
        let meter = Written(TimeSignature::new(6, 8).unwrap());
        assert_eq!(serde_json::to_string(&meter).unwrap(), "\"6/8\"");
        assert_eq!(read::<Written<TimeSignature>>("\"6/8\""), Ok(meter));
        assert!(read::<Written<TimeSignature>>("\"6/7\"").is_err());
        // A spelling a person might be understood by is not how a file writes it.
        let spaced = read::<Written<TimeSignature>>("\" 6/8\"");
        assert_eq!(spaced, Err("` 6/8` is written `6/8`".into()));
    }
}
