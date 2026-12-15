//! The form a name a person gives must have.

use crate::choice::normalize_choice_token;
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
/// cell with no dot raised, the Khitan small script filler, the marks that anchor, part
/// and end an interlinear annotation, and the notehead that is not drawn.
const BLANK: [RangeInclusive<char>; 4] = [
    '\u{2800}'..='\u{2800}',
    '\u{16FE4}'..='\u{16FE4}',
    '\u{FFF9}'..='\u{FFFB}',
    '\u{1D159}'..='\u{1D159}',
];

/// The zero width joiner.
const ZWJ: char = '\u{200D}';

/// The viramas: the characters Unicode gives Indic_Syllabic_Category=Virama, as
/// `IndicSyllabicCategory.txt` lists them in version 17.0, each of them of canonical
/// combining class 9. A zero width joiner after one asks for the form the consonant
/// before it takes with nothing after it: a half form, a chillu, a khanda ta.
const VIRAMAS: [char; 27] = [
    '\u{094D}',
    '\u{09CD}',
    '\u{0A4D}',
    '\u{0ACD}',
    '\u{0B4D}',
    '\u{0BCD}',
    '\u{0C4D}',
    '\u{0CCD}',
    '\u{0D4D}',
    '\u{0DCA}',
    '\u{1B44}',
    '\u{A806}',
    '\u{A8C4}',
    '\u{A9C0}',
    '\u{11046}',
    '\u{110B9}',
    '\u{111C0}',
    '\u{11235}',
    '\u{1134D}',
    '\u{11442}',
    '\u{114C2}',
    '\u{115BF}',
    '\u{1163F}',
    '\u{116B6}',
    '\u{11839}',
    '\u{119E0}',
    '\u{11C3F}',
];

/// The waving black flag, which a run of tags after it makes the flag of a place.
const TAG_BASE: char = '\u{1F3F4}';

/// The tags that spell out a place, and the one that ends the spelling.
const TAGS: RangeInclusive<char> = '\u{E0020}'..='\u{E007E}';
const CANCEL_TAG: char = '\u{E007F}';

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
    /// too, and they are seen in what they act on. The Mongolian vowel separator joins
    /// a letter to the vowel after it, so it is a joiner. Each Egyptian hieroglyph format
    /// control is a joiner too, seen between two characters that are seen: the joiners,
    /// the insertions and the overlay stand there. The brackets of a segment or of an
    /// enclosure stand beside another control or at an end of a group as well, and
    /// there they are not seen by this rule.
    fn of(ch: char) -> Self {
        let within = |ranges: &[RangeInclusive<char>]| ranges.iter().any(|run| run.contains(&ch));
        match ch {
            '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                Self::Break
            }
            '\u{180E}' | '\u{200C}' | ZWJ | '\u{13430}'..='\u{1343F}' => Self::Joiner,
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

/// How many characters at the start of `text` are tags that spell out a place and the
/// tag that ends them: none unless at least one spells and the one that ends follows.
fn tag_run(text: &str) -> usize {
    let spelled = text.chars().take_while(|ch| TAGS.contains(ch)).count();
    let ended = text.chars().nth(spelled) == Some(CANCEL_TAG);
    if spelled > 0 && ended {
        spelled + 1
    } else {
        0
    }
}

/// What a person sees of `text`: the characters that show, in order, with a break or a
/// run of breaks as one space. This is the one rule of what is seen.
///
/// A selector shows only right after a character that is seen, and a joiner only between
/// two, the first of which may have its form picked; anywhere else either is left out.
/// A zero width joiner right after a virama shows whatever follows it, in the form it
/// gives the consonant. A run of tags after the waving black flag shows as the flag of a
/// place when it ends with the tag that ends a spelling, and is left out when it does not.
fn seen(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    // The character last kept and how it shows, and a joiner kept back until a character
    // that is seen follows it.
    let mut last: Option<(char, Look)> = None;
    let mut joiner = None;
    let mut rest = text.chars();
    while let Some(ch) = rest.next() {
        let look = Look::of(ch);
        let waiting = joiner.take();
        let before = last.map(|(_, look)| look);
        let shown = match look {
            Look::Seen => {
                kept.extend(waiting);
                Some(ch)
            }
            Look::Space => Some(ch),
            Look::Break => (before != Some(Look::Break)).then_some(' '),
            Look::Selector => (before == Some(Look::Seen)).then_some(ch),
            Look::Joiner if ch == ZWJ && last.is_some_and(|(at, _)| VIRAMAS.contains(&at)) => {
                Some(ch)
            }
            Look::Joiner => {
                if matches!(before, Some(Look::Seen | Look::Selector)) {
                    joiner = Some(ch);
                }
                None
            }
            Look::Unseen => None,
        };
        if let Some(shown) = shown {
            kept.push(shown);
            last = Some((shown, look));
            if shown == TAG_BASE {
                let run = tag_run(rest.as_str());
                kept.extend(rest.by_ref().take(run));
            }
        }
    }
    kept
}

/// What is seen of the first `most` characters of text a person sees all of, with no
/// space left at the end. Whatever the cut parted from what it acted on is left out by
/// the rule that leaves it out anywhere.
fn shortened(seen_text: &str, most: usize) -> String {
    let cut: String = seen_text.chars().take(most).collect();
    seen(&cut).trim_end().to_owned()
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

/// How much of a name text someone writes gives, from none of it to all of it. Each is
/// more than the one before: a name the text is wholly also begins with it, and one that
/// begins with it has it in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Called {
    /// The name does not have the text in it.
    Not,
    /// The name has the text in it, though not at its start.
    Within,
    /// The name begins with the text and is more than it.
    AtStart,
    /// The text is the name.
    Wholly,
}

/// How much of `name` the text gives, the two compared as a choice is
/// ([`normalize_choice_token`]): whatever the letter case the standard library lowers,
/// with the space around the text trimmed, and with each space, hyphen, underscore or
/// slash standing for any other of them, one for one, so `filter_a` calls `Filter A` and
/// `filter__a` does not. Blank text, and text of nothing but those marks, calls no name,
/// so a name of nothing but those marks is called by no text.
pub fn called(name: &str, text: &str) -> Called {
    let (name, text) = (normalize_choice_token(name), normalize_choice_token(text));
    if text.is_empty() {
        Called::Not
    } else if name == text {
        Called::Wholly
    } else if name.starts_with(&text) {
        Called::AtStart
    } else if name.contains(&text) {
        Called::Within
    } else {
        Called::Not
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
    fn text_calls_a_name_whatever_the_letter_case_the_standard_library_lowers() {
        assert_eq!(called("Filter A", "Filter A"), Called::Wholly);
        assert_eq!(called("Filter A", "  fILTER a "), Called::Wholly);
        assert_eq!(called("Filter A", "filter_a"), Called::Wholly);
        assert_eq!(called("Filter A", "FILTER-A"), Called::Wholly);
        assert_eq!(called("Filter/A", "filter a"), Called::Wholly);
        assert_eq!(called("Ölfilter", "ÖLFILTER"), Called::Wholly);
        assert_eq!(called("Фильтр", "фИЛЬТР"), Called::Wholly);
        assert_eq!(called("ΟΔΟΣ", "οδος"), Called::Wholly);
        assert_eq!(called("Filter A", "fil"), Called::AtStart);
        assert_eq!(called("Ölfilter", "ÖL"), Called::AtStart);
        assert_eq!(called("Filter A", "ER a"), Called::Within);
        assert_eq!(called("Großer Hall", "HALL"), Called::Within);
        assert_eq!(called("Filter A", "filter b"), Called::Not);
        assert_eq!(called("Filter A", "Filter AB"), Called::Not);
        assert_eq!(called("Filter A", "  "), Called::Not);
        // A final sigma is a sigma, so a name ending in one is the start of a longer one.
        assert_eq!(called("ΟΔΟΣΤ", "ΟΔΟΣ"), Called::AtStart);
        assert_eq!(called("οδος", "ΟΔΟΣ"), Called::Wholly);
        // Text of nothing but marks between words is blank.
        assert_eq!(called("Filter-A", "-"), Called::Not);
        assert_eq!(called("Filter A", " _ / "), Called::Not);
        // Each mark stands for one other, so two do not call a name with one.
        assert_eq!(called("Filter A", "filter__a"), Called::Not);
        // A name of nothing but marks is called by no text, not even its own.
        assert_eq!(called("-", "-"), Called::Not);
        assert_eq!(called("_/_", "_/_"), Called::Not);
        assert!(Called::Not < Called::Within);
        assert!(Called::Within < Called::AtStart);
        assert!(Called::AtStart < Called::Wholly);
    }

    #[test]
    fn what_is_not_folded_stays_apart() {
        // A sharp s is not a double s.
        assert_eq!(called("Straße", "STRASSE"), Called::Not);
        // A letter composed is not the same letter decomposed: é against e and an acute.
        assert_eq!(called("Caf\u{e9}", "Cafe\u{301}"), Called::Not);
        // A full-width letter is not its narrow form.
        assert_eq!(called("Pad", "\u{ff30}ad"), Called::Not);
        // A ligature is not its letters.
        assert_eq!(called("Fine", "\u{fb01}ne"), Called::Not);
        // The Turkish dotted capital I lowers to an i and a combining dot, not to an i.
        assert_eq!(called("Kick", "K\u{130}CK"), Called::Not);
        // The dotless i is a letter of its own.
        assert_eq!(called("Kick", "K\u{131}ck"), Called::Not);
    }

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
            '\u{16FE4}',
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
            // The Mongolian vowel separator between a letter and the vowel it parts,
            // and a format control between two hieroglyphs, join as a joiner does.
            "ᠬᠠᠷ\u{180E}ᠠ",
            "𓀀\u{13430}𓀁",
            "𓀀\u{1343F}𓀁",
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
            "\u{180E}",
            "ᠬᠠᠷ\u{180E}",
            "\u{180E}ᠠ",
            "\u{13430}",
            "\u{13430}𓀁",
            "𓀀\u{1343F}",
        ] {
            assert_eq!(
                Name::<16>::new(unseen),
                Err(NameError::Unseen),
                "{unseen:?}"
            );
        }
    }

    /// The flag of England: the waving black flag, the tags that spell `gbeng`, and the
    /// tag that ends them.
    const ENGLAND: &str = "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";

    /// The virama of every script that has one, as Unicode 17.0 lists them.
    const SCRIPT_VIRAMAS: [(&str, char); 27] = [
        ("Devanagari", '\u{094D}'),
        ("Bengali", '\u{09CD}'),
        ("Gurmukhi", '\u{0A4D}'),
        ("Gujarati", '\u{0ACD}'),
        ("Oriya", '\u{0B4D}'),
        ("Tamil", '\u{0BCD}'),
        ("Telugu", '\u{0C4D}'),
        ("Kannada", '\u{0CCD}'),
        ("Malayalam", '\u{0D4D}'),
        ("Sinhala", '\u{0DCA}'),
        ("Balinese", '\u{1B44}'),
        ("Syloti Nagri", '\u{A806}'),
        ("Saurashtra", '\u{A8C4}'),
        ("Javanese", '\u{A9C0}'),
        ("Brahmi", '\u{11046}'),
        ("Kaithi", '\u{110B9}'),
        ("Sharada", '\u{111C0}'),
        ("Khojki", '\u{11235}'),
        ("Grantha", '\u{1134D}'),
        ("Newa", '\u{11442}'),
        ("Tirhuta", '\u{114C2}'),
        ("Siddham", '\u{115BF}'),
        ("Modi", '\u{1163F}'),
        ("Takri", '\u{116B6}'),
        ("Dogra", '\u{11839}'),
        ("Nandinagari", '\u{119E0}'),
        ("Bhaiksuki", '\u{11C3F}'),
    ];

    #[test]
    fn a_joiner_after_the_virama_of_any_script_is_seen_and_after_another_mark_is_not() {
        let salvaged = |text: &str| Name::<16>::salvaged(text).map(String::from);
        // What the joiner is seen in is the virama's, whatever stands before it.
        for (script, virama) in SCRIPT_VIRAMAS {
            let text = format!("क{virama}\u{200D}");
            assert_eq!(
                Name::<16>::new(&text).map(String::from),
                Ok(text.clone()),
                "{script}"
            );
            assert_eq!(salvaged(&text), Some(text), "{script}");
        }
        // After an accent, a sign for a nasal or a vowel, or a length mark, a joiner needs
        // something seen after it, and is left out with nothing after it.
        for mark in ['\u{0301}', '\u{0902}', '\u{093F}', '\u{0D57}'] {
            let text = format!("क{mark}\u{200D}");
            assert_eq!(Name::<16>::new(&text), Err(NameError::Unseen), "{mark:?}");
            assert_eq!(salvaged(&text), Some(format!("क{mark}")), "{mark:?}");
            let joined = format!("क{mark}\u{200D}ष");
            assert_eq!(Name::<16>::new(&joined).map(String::from), Ok(joined));
        }
        // A second joiner after the one a virama shows has nothing seen before it.
        let twice = "क\u{094D}\u{200D}\u{200C}ष";
        assert_eq!(Name::<16>::new(twice), Err(NameError::Unseen));
        assert_eq!(salvaged(twice).as_deref(), Some("क\u{094D}\u{200D}ष"));
        assert_eq!(
            salvaged("a\u{200D}\u{200C}b").as_deref(),
            Some("a\u{200C}b")
        );
    }

    #[test]
    fn every_egyptian_hieroglyph_format_control_is_seen_between_two_hieroglyphs() {
        for control in '\u{13430}'..='\u{1343F}' {
            let joined = format!("𓀀{control}𓀁");
            assert_eq!(Name::<16>::new(&joined).map(String::from), Ok(joined));
            for alone in [
                format!("{control}"),
                format!("{control}𓀁"),
                format!("𓀀{control}"),
            ] {
                assert_eq!(Name::<16>::new(&alone), Err(NameError::Unseen), "{alone:?}");
            }
        }
    }

    #[test]
    fn a_zero_width_joiner_after_a_virama_is_seen_with_nothing_after_it() {
        // A chillu written with a joiner, a khanda ta, and a half form at the end of a
        // word, each a consonant, its virama and a zero width joiner.
        for seen in ["ന്\u{200D}", "ত্\u{200D}", "क्\u{200D}", "अक्\u{200D} ब"]
        {
            assert_eq!(Name::<16>::new(seen).unwrap().as_str(), seen);
        }
        // A non-joiner after a virama, and a joiner after a consonant with no virama,
        // still need something seen after them.
        for unseen in ["ന്\u{200C}", "ന\u{200D}", "\u{0D4D}\u{200D}\u{200D}"] {
            assert_eq!(
                Name::<16>::new(unseen),
                Err(NameError::Unseen),
                "{unseen:?}"
            );
        }
    }

    #[test]
    fn a_run_of_tags_after_a_flag_is_seen_as_the_flag_of_a_place() {
        assert_eq!(Name::<16>::new(ENGLAND).unwrap().as_str(), ENGLAND);
        let either_side = format!("a{ENGLAND}\u{FE0F} b");
        assert_eq!(Name::<16>::new(&either_side).unwrap().as_str(), either_side);
        // Tags that do not end, that spell nothing, or that follow anything but the flag
        // are not seen.
        for unseen in [
            "🏴\u{E0067}\u{E0062}",
            "🏴\u{E007F}",
            "a\u{E0067}\u{E007F}",
            "🏳\u{E0067}\u{E007F}",
            "\u{E0067}\u{E007F}",
        ] {
            assert_eq!(
                Name::<16>::new(unseen),
                Err(NameError::Unseen),
                "{unseen:?}"
            );
        }
        let salvaged = |text: &str| Name::<16>::salvaged(text).map(String::from);
        assert_eq!(salvaged("🏴\u{E0067}\u{E0062}").as_deref(), Some("🏴"));
        assert_eq!(salvaged("a\u{E0067}\u{E007F}b").as_deref(), Some("ab"));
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
        // A cut keeps what is seen where it falls: a joiner after a virama stays, and a
        // flag parted from the tag that ends its spelling is the flag alone.
        assert_eq!(
            salvaged("Bass ന്\u{200D}x").as_deref(),
            Some("Bass ന്\u{200D}")
        );
        assert_eq!(
            salvaged(&format!("Flag {ENGLAND}")).as_deref(),
            Some("Flag 🏴")
        );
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

    /// Text made at random from a few characters of every kind a name can hold or
    /// leave out, the same texts on every run.
    fn texts(count: usize, longest: usize) -> impl Iterator<Item = String> {
        const KINDS: [char; 30] = [
            'a',
            'ß',
            '👩',
            '🎤',
            'ന',
            '𓀀',
            '\u{0301}',
            '\u{0D4D}',
            TAG_BASE,
            '\u{E0067}',
            '\u{E0062}',
            CANCEL_TAG,
            ZWJ,
            '\u{200C}',
            '\u{180E}',
            '\u{13430}',
            '\u{FE0F}',
            '\u{180B}',
            '\u{E0100}',
            ' ',
            '\u{3000}',
            '\n',
            '\t',
            '\u{2028}',
            '\u{0}',
            '\u{AD}',
            '\u{200B}',
            '\u{2800}',
            '\u{16FE4}',
            '\u{E0020}',
        ];
        // A xorshift generator from a fixed seed.
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        (0..count).map(move |_| {
            let length = next(longest + 1);
            (0..length).map(|_| KINDS[next(KINDS.len())]).collect()
        })
    }

    #[test]
    fn whatever_text_comes_from_outside_its_salvaged_name_is_a_name() {
        for text in texts(40_000, 14) {
            let salvaged = Name::<6>::salvaged(&text);
            if let Some(name) = &salvaged {
                assert!(!name.is_empty() && name.chars().count() <= 6, "{text:?}");
                assert_eq!(Name::<6>::new(name).as_ref(), Ok(name), "{text:?}");
                assert_eq!(Name::<6>::salvaged(name).as_ref(), Some(name), "{text:?}");
            }
            // Text that is a name already is the name it is salvaged as.
            if let Ok(name) = Name::<6>::new(&text) {
                assert_eq!(salvaged, Some(name), "{text:?}");
            }
        }
        for text in texts(4_000, 40) {
            let Some(name) = Name::<24>::salvaged(&text) else {
                continue;
            };
            for number in [2, 1_000, usize::MAX] {
                let numbered = name.numbered(number);
                assert_eq!(Name::<24>::new(&numbered), Ok(numbered), "{text:?}");
            }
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
        // Nor does it take a joiner from the virama it follows.
        let chillu = Name::<24>::new("Nineteen charactersന്\u{200D}xy").unwrap();
        assert_eq!(
            chillu.numbered(2).as_str(),
            "Nineteen charactersന്\u{200D} 2"
        );
    }

    #[test]
    fn a_name_written_in_the_source_is_the_name_its_text_gives() {
        let fixed: Name<8> = crate::name!("Out 1");
        assert_eq!(fixed, Name::new("Out 1").unwrap());
        assert_eq!(fixed.len(), 5);
    }
}
