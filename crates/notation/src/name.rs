//! The form a name a person gives must have.

use std::borrow::Cow;
use std::fmt;
use std::ops::{Deref, RangeInclusive};
use std::str::FromStr;

/// A name a person gave something: the text with the space around it trimmed, at least
/// one character and at most `MAX`, holding nothing a person does not see.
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
    /// It holds a character that is not seen: a break, a control character, one that
    /// shows nothing, or a joiner or a variation selector with nothing seen to act on.
    Unseen,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a name needs at least one character"),
            Self::TooLong { most } => write!(f, "a name has at most {most} characters"),
            Self::Unseen => f.write_str("a name cannot hold a character that is not seen"),
        }
    }
}

impl std::error::Error for NameError {}

/// The code points Unicode gives the property Default_Ignorable_Code_Point, as its
/// `DerivedCoreProperties.txt` lists them in version 17.0: those a renderer shows nothing
/// for unless it acts on them. Rising, each range inclusive.
const DEFAULT_IGNORABLE: [RangeInclusive<char>; 17] = [
    '\u{AD}'..='\u{AD}',
    '\u{34F}'..='\u{34F}',
    '\u{61C}'..='\u{61C}',
    '\u{115F}'..='\u{1160}',
    '\u{17B4}'..='\u{17B5}',
    '\u{180B}'..='\u{180F}',
    '\u{200B}'..='\u{200F}',
    '\u{202A}'..='\u{202E}',
    '\u{2060}'..='\u{206F}',
    '\u{3164}'..='\u{3164}',
    '\u{FE00}'..='\u{FE0F}',
    '\u{FEFF}'..='\u{FEFF}',
    '\u{FFA0}'..='\u{FFA0}',
    '\u{FFF0}'..='\u{FFF8}',
    '\u{1BCA0}'..='\u{1BCA3}',
    '\u{1D173}'..='\u{1D17A}',
    '\u{E0000}'..='\u{E0FFF}',
];

/// Characters that show nothing though Unicode does not mark them ignorable: the braille
/// cell with no dot raised, the marks that anchor, part and end an interlinear
/// annotation, and the notehead that is not drawn.
const BLANK: [RangeInclusive<char>; 3] = [
    '\u{2800}'..='\u{2800}',
    '\u{FFF9}'..='\u{FFFB}',
    '\u{1D159}'..='\u{1D159}',
];

/// How a character shows in a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// It is seen on its own.
    Seen,
    /// It is space between words.
    Space,
    /// It ends a line or a paragraph, or moves along one: what a name made from text
    /// outside keeps as a space.
    Break,
    /// It is seen only in how the two characters either side of it join.
    Joiner,
    /// It is seen only in the form it picks for the character before it.
    Selector,
    /// It shows nothing wherever it is.
    Unseen,
}

impl Look {
    /// How `ch` shows. Unicode marks the joiners and the variation selectors ignorable
    /// too, and they are seen in what they act on.
    fn of(ch: char) -> Self {
        let within = |ranges: &[RangeInclusive<char>]| ranges.iter().any(|run| run.contains(&ch));
        match ch {
            '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                Self::Break
            }
            '\u{200C}' | '\u{200D}' => Self::Joiner,
            '\u{180B}'..='\u{180D}'
            | '\u{180F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{E0100}'..='\u{E01EF}' => Self::Selector,
            _ if ch.is_control() || within(&DEFAULT_IGNORABLE) || within(&BLANK) => Self::Unseen,
            _ if ch.is_whitespace() => Self::Space,
            _ => Self::Seen,
        }
    }
}

/// What a person sees of `text`: the characters that show, in order, with a break or a
/// run of breaks as one space. A selector shows only right after a character that is
/// seen, and a joiner only between two, the first of which may have its form picked;
/// anywhere else either is left out.
fn seen(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    // How the character last kept shows, and a joiner kept back until a character that
    // is seen follows it.
    let mut last = None;
    let mut joiner = None;
    for ch in text.chars() {
        let look = Look::of(ch);
        let waiting = joiner.take();
        let shown = match look {
            Look::Seen => {
                kept.extend(waiting);
                Some(ch)
            }
            Look::Space => Some(ch),
            Look::Break => (last != Some(Look::Break)).then_some(' '),
            Look::Selector => (last == Some(Look::Seen)).then_some(ch),
            Look::Joiner => {
                if matches!(last, Some(Look::Seen | Look::Selector)) {
                    joiner = Some(ch);
                }
                None
            }
            Look::Unseen => None,
        };
        if let Some(shown) = shown {
            kept.push(shown);
            last = Some(look);
        }
    }
    kept
}

/// The first `most` characters of text a person sees all of, with no space left at the
/// end, nor a joiner parted from the character it joined to.
fn shortened(seen: &str, most: usize) -> String {
    let cut: String = seen.chars().take(most).collect();
    let joiner = |ch| Look::of(ch) == Look::Joiner;
    cut.trim_end().trim_end_matches(joiner).to_owned()
}

impl<const MAX: usize> Name<MAX> {
    /// The name this text gives, with the space around it trimmed. Text is a name when
    /// what a person sees of it is the whole of it.
    pub fn new(text: &str) -> Result<Self, NameError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(NameError::Empty);
        }
        if seen(text) != text {
            return Err(NameError::Unseen);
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
    /// file. A run of breaks and tabs becomes a space, other characters that are not
    /// seen are dropped, and what is left is trimmed and cut to `MAX` characters. None
    /// when nothing is left.
    pub fn salvaged(text: &str) -> Option<Self> {
        let cut = shortened(seen(text).trim(), MAX);
        (!cut.is_empty()).then_some(Self(Cow::Owned(cut)))
    }

    /// This name with a number after it, as the second thing of a name is called. The
    /// name is shortened to make room. A kind of name too short to hold a number does
    /// not compile.
    pub fn numbered(&self, number: usize) -> Self {
        const {
            assert!(MAX >= 24, "a name this short has no room for a number");
        }
        let tag = format!(" {number}");
        let stem = shortened(&self.0, MAX - tag.len());
        Self(Cow::Owned(format!("{stem}{tag}")))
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
        assert_eq!(name("Le\nad"), Err(NameError::Unseen));
        assert_eq!(name("Le\u{9b}ad"), Err(NameError::Unseen));
        // The bound counts characters, and the space trimmed away is not counted.
        assert_eq!(name("  ÄÖÜäöüß♪  ").unwrap().chars().count(), 8);
        assert_eq!(name("123456789"), Err(NameError::TooLong { most: 8 }));
        assert_eq!("Lead".parse::<Name<8>>().unwrap().to_string(), "Lead");
        assert_eq!(String::from(name("Lead").unwrap()), "Lead");
    }

    #[test]
    fn a_name_holds_only_characters_that_are_seen() {
        // A break is space at either end of a name, and not seen inside one.
        for ch in ['\u{0B}', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}'] {
            let text = format!("a{ch}b");
            assert_eq!(Name::<8>::new(&text), Err(NameError::Unseen), "{text:?}");
        }
        // Another control; characters of every run Unicode marks
        // Default_Ignorable_Code_Point, but for the selectors; and blanks it does not mark.
        let unseen = [
            '\u{9B}',
            '\u{AD}',
            '\u{34F}',
            '\u{61C}',
            '\u{115F}',
            '\u{1160}',
            '\u{17B4}',
            '\u{17B5}',
            '\u{180E}',
            '\u{200B}',
            '\u{200F}',
            '\u{202A}',
            '\u{202E}',
            '\u{2060}',
            '\u{2065}',
            '\u{206F}',
            '\u{3164}',
            '\u{FEFF}',
            '\u{FFA0}',
            '\u{FFF0}',
            '\u{FFF8}',
            '\u{1BCA0}',
            '\u{1BCA3}',
            '\u{1D173}',
            '\u{1D17A}',
            '\u{E0000}',
            '\u{E0001}',
            '\u{E0020}',
            '\u{E007F}',
            '\u{E01F0}',
            '\u{E0FFF}',
            '\u{2800}',
            '\u{1D159}',
            '\u{FFF9}',
            '\u{FFFB}',
        ];
        for ch in unseen {
            for text in [
                format!("a{ch}b"),
                format!("{ch}"),
                format!("{ch}a"),
                format!("a{ch}"),
            ] {
                assert_eq!(Name::<8>::new(&text), Err(NameError::Unseen), "{text:?}");
            }
        }
    }

    #[test]
    fn a_joiner_or_a_variation_selector_is_seen_only_in_what_it_acts_on() {
        // A joiner between two characters that are seen shapes them, and a selector after
        // one picks its form: Persian spelling, emoji, a variant of a kanji or of a
        // Mongolian letter.
        for seen in [
            "می\u{200C}خواهم",
            "👩\u{200D}🎤",
            "❤\u{FE0F}",
            "🏳\u{FE0F}\u{200D}🌈",
            "葛\u{E0100}城",
            "ᠭ\u{180B}ᠠ",
        ] {
            assert_eq!(Name::<16>::new(seen).unwrap().as_str(), seen);
        }
        // With nothing seen to act on, each is not seen at all.
        for unseen in [
            "\u{200D}",
            "\u{200D}a",
            "a\u{200C}",
            "a\u{200D} b",
            "a \u{200D}b",
            "a\u{200D}\u{200D}b",
            "\u{FE0F}",
            "\u{FE0F}a",
            "a \u{FE0F}",
            "a\u{FE0F}\u{FE0F}",
            "a\u{180B}\u{180B}",
        ] {
            assert_eq!(
                Name::<16>::new(unseen),
                Err(NameError::Unseen),
                "{unseen:?}"
            );
        }
    }

    #[test]
    fn a_name_in_any_script_is_a_name() {
        for name in [
            "Lead Synth 2",
            "Señor ♪",
            "Ünterwelt-Bass",
            "Басовая линия",
            "Μπάσο",
            "בס ראשי",
            "خط الباص",
            "बास लाइन",
            "เบส",
            "ベース\u{3000}ライン",
            "低音线",
            "베이스 라인",
            "Kick #2 (808)",
            "🥁 Drums",
        ] {
            assert_eq!(Name::<32>::new(name).unwrap().as_str(), name);
        }
    }

    #[test]
    fn a_break_in_text_from_outside_leaves_a_space() {
        for text in [
            "Kick\u{0B}Loud",
            "Kick\u{0C}Loud",
            "Kick\u{85}Loud",
            "Kick\u{2028}Loud",
            "Kick\u{2029}\nLoud",
        ] {
            let name = Name::<16>::salvaged(text).map(String::from);
            assert_eq!(name.as_deref(), Some("Kick Loud"), "{text:?}");
        }
        let marked = Name::<16>::salvaged("\u{FEFF}Kick\u{200B}Loud\u{202E}");
        assert_eq!(marked.map(String::from).as_deref(), Some("KickLoud"));
    }

    #[test]
    fn a_blank_name_may_stand_for_none() {
        assert_eq!(Name::<8>::or_none("   "), Ok(None));
        assert_eq!(
            Name::<8>::or_none(" Bass ").unwrap().unwrap().as_str(),
            "Bass"
        );
        assert_eq!(Name::<8>::or_none("A\u{0}"), Err(NameError::Unseen));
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
        // A joiner or a selector with nothing seen to act on is dropped, and cutting does
        // not leave a joiner at the end.
        assert_eq!(
            salvaged("\u{FE0F}Hi \u{200D}hat\u{200D}").as_deref(),
            Some("Hi hat")
        );
        assert_eq!(salvaged("Snare 1\u{200D}2").as_deref(), Some("Snare 1"));
        for text in [
            "Kick",
            " a\tb ",
            "ÄÖÜäöüß♪♪♪",
            "👩\u{200D}🎤 \u{200D}a",
            "❤\u{FE0F}\u{200D}🔥",
            "\u{3164}Bass\u{2800}",
        ] {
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
        // Shortening does not leave a joiner with nothing after it to join to.
        let joined = Name::<24>::new("Twenty characters xy👩\u{200D}🎤").unwrap();
        assert_eq!(joined.numbered(2).as_str(), "Twenty characters xy👩 2");
        let numbered = joined.numbered(2);
        assert_eq!(Name::<24>::new(&numbered), Ok(numbered));
    }

    #[test]
    fn a_name_written_in_the_source_is_the_name_its_text_gives() {
        let fixed: Name<8> = crate::name!("Out 1");
        assert_eq!(fixed, Name::new("Out 1").unwrap());
        assert_eq!(fixed.len(), 5);
    }
}
