//! The form a name a person gives must have.

use std::borrow::Cow;
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

/// A name a person gave something: the text with the space around it trimmed, at least
/// one character and at most `MAX`, none of them a control character.
///
/// Text becomes a name once, where it enters ([`Name::new`]), and whatever holds a name
/// after that has nothing left to check.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name<const MAX: usize>(Cow<'static, str>);

/// Why text is not a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// Nothing is left once the space around it is trimmed.
    Empty,
    /// It has more characters than a name of this kind may.
    TooLong { most: usize },
    /// It holds a control character, such as a line break.
    Control,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a name needs at least one character"),
            Self::TooLong { most } => write!(f, "a name has at most {most} characters"),
            Self::Control => f.write_str("a name cannot hold a control character"),
        }
    }
}

impl std::error::Error for NameError {}

impl<const MAX: usize> Name<MAX> {
    /// The name this text gives, with the space around it trimmed.
    pub fn new(text: &str) -> Result<Self, NameError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(NameError::Empty);
        }
        if text.chars().any(char::is_control) {
            return Err(NameError::Control);
        }
        if text.chars().count() > MAX {
            return Err(NameError::TooLong { most: MAX });
        }
        Ok(Self(Cow::Owned(text.to_owned())))
    }

    /// The name this text gives, or none when the text is blank.
    pub fn or_none(text: &str) -> Result<Option<Self>, NameError> {
        match Self::new(text) {
            Ok(name) => Ok(Some(name)),
            Err(NameError::Empty) => Ok(None),
            Err(refused) => Err(refused),
        }
    }

    /// The name that can be made of text from outside, such as a label inside a sample
    /// file. A line break or a tab becomes a space, other control characters are
    /// dropped, and what is left is trimmed and cut to `MAX` characters. None when
    /// nothing is left.
    pub fn salvaged(text: &str) -> Option<Self> {
        let mut kept = String::with_capacity(text.len());
        let mut spaced = false;
        for ch in text.chars() {
            if !ch.is_control() {
                kept.push(ch);
                spaced = false;
            } else if matches!(ch, '\t' | '\n' | '\r') && !spaced {
                kept.push(' ');
                spaced = true;
            }
        }
        let cut: String = kept.trim().chars().take(MAX).collect();
        let cut = cut.trim_end();
        (!cut.is_empty()).then(|| Self(Cow::Owned(cut.to_owned())))
    }

    /// This name with a number after it, as the second thing of a name is called. The
    /// name is shortened to make room. A kind of name too short to hold a number does
    /// not compile.
    pub fn numbered(&self, number: usize) -> Self {
        const {
            assert!(MAX >= 24, "a name this short has no room for a number");
        }
        let tag = format!(" {number}");
        let stem: String = self.0.chars().take(MAX - tag.len()).collect();
        Self(Cow::Owned(format!("{}{tag}", stem.trim_end())))
    }

    /// A name written out in the source, through [`name!`](crate::name!), which makes it
    /// when the program is built. Such a name is plain printable ASCII with no space at
    /// either end, which is always a name.
    ///
    /// # Panics
    ///
    /// When the text is not such a name. Inside `name!` that stops the build.
    pub const fn fixed(text: &'static str) -> Self {
        let bytes = text.as_bytes();
        assert!(
            !bytes.is_empty() && bytes.len() <= MAX,
            "a name written in the source is too short or too long"
        );
        assert!(
            bytes[0] != b' ' && bytes[bytes.len() - 1] != b' ',
            "a name written in the source has no space at either end"
        );
        let mut at = 0;
        while at < bytes.len() {
            assert!(
                bytes[at] >= b' ' && bytes[at] <= b'~',
                "a name written in the source is printable ASCII"
            );
            at += 1;
        }
        Self(Cow::Borrowed(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A [`Name`] written out in the source, checked when the program is built:
///
/// ```
/// use cadence_notation::name::Name;
/// let master: Name<80> = cadence_notation::name!("Master");
/// assert_eq!(master.as_str(), "Master");
/// ```
///
/// ```compile_fail
/// use cadence_notation::name::Name;
/// let blank: Name<80> = cadence_notation::name!("");
/// ```
///
/// ```compile_fail
/// use cadence_notation::name::Name;
/// let long: Name<4> = cadence_notation::name!("Master");
/// ```
#[macro_export]
macro_rules! name {
    ($text:literal) => {
        const { $crate::name::Name::fixed($text) }
    };
}

impl<const MAX: usize> Deref for Name<MAX> {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl<const MAX: usize> PartialEq<str> for Name<MAX> {
    fn eq(&self, text: &str) -> bool {
        self.as_str() == text
    }
}

impl<const MAX: usize> AsRef<str> for Name<MAX> {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl<const MAX: usize> fmt::Display for Name<MAX> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<const MAX: usize> FromStr for Name<MAX> {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        Self::new(text)
    }
}

impl<const MAX: usize> From<Name<MAX>> for String {
    fn from(name: Name<MAX>) -> Self {
        name.0.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_a_name_once_trimmed_bounded_and_free_of_control_characters() {
        let name = |text: &str| Name::<8>::new(text);
        assert_eq!(name("  Lead ").unwrap().as_str(), "Lead");
        assert_eq!(name("Señor ♪").unwrap().as_str(), "Señor ♪");
        assert_eq!(name(""), Err(NameError::Empty));
        assert_eq!(name(" \t\n "), Err(NameError::Empty));
        assert_eq!(name("Le\nad"), Err(NameError::Control));
        assert_eq!(name("Le\u{9b}ad"), Err(NameError::Control));
        // The bound counts characters, and the space trimmed away is not counted.
        assert_eq!(name("  ÄÖÜäöüß♪  ").unwrap().chars().count(), 8);
        assert_eq!(name("123456789"), Err(NameError::TooLong { most: 8 }));
        assert_eq!("Lead".parse::<Name<8>>().unwrap().to_string(), "Lead");
        assert_eq!(String::from(name("Lead").unwrap()), "Lead");
    }

    #[test]
    fn a_blank_name_may_stand_for_none() {
        assert_eq!(Name::<8>::or_none("   "), Ok(None));
        assert_eq!(
            Name::<8>::or_none(" Bass ").unwrap().unwrap().as_str(),
            "Bass"
        );
        assert_eq!(Name::<8>::or_none("A\u{0}"), Err(NameError::Control));
    }

    #[test]
    fn text_from_outside_is_made_into_a_name_where_one_can_be() {
        let salvaged = |text: &str| Name::<8>::salvaged(text).map(String::from);
        assert_eq!(
            salvaged(" Kick\r\n\tLoud\u{0} ").as_deref(),
            Some("Kick Lou")
        );
        assert_eq!(salvaged("Hi-hat open").as_deref(), Some("Hi-hat o"));
        // Cutting does not leave a space at the end.
        assert_eq!(salvaged("Snare 1 rim").as_deref(), Some("Snare 1"));
        assert_eq!(salvaged(" \u{7}\n "), None);
        for text in ["Kick", " a\tb ", "ÄÖÜäöüß♪♪♪"] {
            let name = Name::<8>::salvaged(text).unwrap();
            assert_eq!(Name::<8>::new(&name), Ok(name));
        }
    }

    #[test]
    fn a_numbered_name_makes_room_for_its_number() {
        let kick = Name::<24>::new("Kick").unwrap();
        assert_eq!(kick.numbered(2).as_str(), "Kick 2");
        let long = Name::<24>::new("An exceedingly long name").unwrap();
        assert_eq!(long.numbered(12).as_str(), "An exceedingly long n 12");
        let spaced = Name::<24>::new("Twenty-one characters x").unwrap();
        assert_eq!(spaced.numbered(100).as_str(), "Twenty-one character 100");
        let numbered = long.numbered(usize::MAX);
        assert_eq!(Name::<24>::new(&numbered), Ok(numbered));
    }

    #[test]
    fn a_name_written_in_the_source_is_the_name_its_text_gives() {
        let fixed: Name<8> = crate::name!("Out 1");
        assert_eq!(fixed, Name::new("Out 1").unwrap());
        assert_eq!(fixed.len(), 5);
    }
}
