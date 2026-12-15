//! Keys as text: a sequence of presses, each a key after any modifiers.
//!
//! Presses are separated by spaces: `g f f`. A press is a key, after the modifiers
//! held with it, each followed by `+`: `Cmd+Shift+z`, `Alt+Left`, `Cmd++`. A key is
//!
//! - a character that is not a space or a control character, written as itself: `a`,
//!   `A`, `?`, `+`, `é`;
//! - one of the named keys: `Space`, `Enter`, `Escape`, `Tab`, `Backspace`, `Delete`,
//!   `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`;
//! - a function key from `F1` to `F24`;
//! - any other character by its code point, `U+` and four to six hexadecimal digits:
//!   `U+00A0`.
//!
//! The modifiers are `Cmd`, `Alt` and `Shift`. Names of keys and modifiers are read
//! in any case and written as above, modifiers in that order.
//!
//! Shift follows the rule [`Key::Char`] states. With nothing but shift held, a
//! character key is the character shift types, and shift is not written: `A` and
//! `?`, never `Shift+a` or `Shift+/`, which are refused. With `Cmd` or `Alt` held, it
//! is the character the key types alone, and shift is written: `Cmd+Shift+z`.

use crate::fault::Fault;
use crate::{MAX_KEYS, MAX_KEY_TEXT};
use cadence_view::input::{Key, Modifiers};
use cadence_workspace::command::Chord;

/// How a key is written.
enum Written {
    Named(&'static str),
    Character(char),
    Function(u8),
}

const fn written(key: Key) -> Written {
    match key {
        Key::Char(' ') => Written::Named("Space"),
        Key::Char(character) => Written::Character(character),
        Key::F(number) => Written::Function(number),
        Key::Enter => Written::Named("Enter"),
        Key::Escape => Written::Named("Escape"),
        Key::Tab => Written::Named("Tab"),
        Key::Backspace => Written::Named("Backspace"),
        Key::Delete => Written::Named("Delete"),
        Key::Left => Written::Named("Left"),
        Key::Right => Written::Named("Right"),
        Key::Up => Written::Named("Up"),
        Key::Down => Written::Named("Down"),
        Key::Home => Written::Named("Home"),
        Key::End => Written::Named("End"),
        Key::PageUp => Written::Named("PageUp"),
        Key::PageDown => Written::Named("PageDown"),
    }
}

/// Every key written by its name, which is what a name is read as.
const NAMED: [Key; 14] = [
    Key::Char(' '),
    Key::Enter,
    Key::Escape,
    Key::Tab,
    Key::Backspace,
    Key::Delete,
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
];

/// The function keys the text names: those a keyboard has.
pub const FUNCTION_KEYS: std::ops::RangeInclusive<u8> = 1..=24;

/// One modifier, as the text names it.
#[derive(Clone, Copy)]
enum Modifier {
    Command,
    Alt,
    Shift,
}

/// The modifiers, in the order they are written.
const MODIFIERS: [(Modifier, &str); 3] = [
    (Modifier::Command, "Cmd"),
    (Modifier::Alt, "Alt"),
    (Modifier::Shift, "Shift"),
];

impl Modifier {
    fn named(name: &str) -> Option<Self> {
        let mut all = MODIFIERS.into_iter();
        all.find_map(|(modifier, written)| written.eq_ignore_ascii_case(name).then_some(modifier))
    }

    fn held(self, modifiers: &mut Modifiers) -> &mut bool {
        match self {
            Self::Command => &mut modifiers.command,
            Self::Alt => &mut modifiers.alt,
            Self::Shift => &mut modifiers.shift,
        }
    }
}

/// Presses as text, separated by spaces.
pub fn write(chords: &[Chord]) -> String {
    let written: Vec<String> = chords.iter().map(write_chord).collect();
    written.join(" ")
}

/// One press as text.
pub fn write_chord(chord: &Chord) -> String {
    let mut written = write_modifiers(chord.modifiers);
    if !written.is_empty() {
        written.push('+');
    }
    written.push_str(&write_key(chord.key));
    written
}

/// The modifiers held, joined by `+`; nothing when none is.
pub fn write_modifiers(modifiers: Modifiers) -> String {
    let mut held = modifiers;
    let named = MODIFIERS
        .iter()
        .filter(|(modifier, _)| *modifier.held(&mut held));
    let names: Vec<&str> = named.map(|(_, name)| *name).collect();
    names.join("+")
}

fn write_key(key: Key) -> String {
    match written(key) {
        Written::Named(name) => name.to_owned(),
        Written::Character(character) if bare(character) => character.to_string(),
        Written::Character(character) => format!("U+{:04X}", u32::from(character)),
        Written::Function(number) => format!("F{number}"),
    }
}

/// Whether a character is written as itself.
fn bare(character: char) -> bool {
    !character.is_whitespace() && !character.is_control()
}

/// The presses a text makes, read from the field `at`.
pub fn read(text: &str, at: &str) -> Result<Vec<Chord>, Fault> {
    if text.len() > MAX_KEY_TEXT {
        let (at, limit) = (at.to_owned(), MAX_KEY_TEXT);
        return Err(Fault::TooLong { at, limit });
    }
    let mut chords = Vec::new();
    for (index, press) in text.split_ascii_whitespace().enumerate() {
        if index == MAX_KEYS {
            let (at, limit) = (at.to_owned(), MAX_KEYS);
            return Err(Fault::TooMany { at, limit });
        }
        chords.push(read_chord(press, &format!("{at}[{index}]"))?);
    }
    if chords.is_empty() {
        return Err(Fault::NoKeys { at: at.to_owned() });
    }
    Ok(chords)
}

/// One press, at the place `at` names.
fn read_chord(text: &str, at: &str) -> Result<Chord, Fault> {
    let mut modifiers = Modifiers::default();
    let mut rest = text;
    while let Some((head, tail)) = rest.split_once('+') {
        let Some(modifier) = Modifier::named(head).filter(|_| !tail.is_empty()) else {
            break;
        };
        let held = modifier.held(&mut modifiers);
        if *held {
            return Err(Fault::RepeatedModifier { at: at.to_owned() });
        }
        *held = true;
        rest = tail;
    }
    let Some(key) = read_key(rest) else {
        return Err(Fault::UnknownKey { at: at.to_owned() });
    };
    let shifted = modifiers.shift && !modifiers.command && !modifiers.alt;
    if shifted && matches!(key, Key::Char(_)) {
        return Err(Fault::ShiftedCharacter { at: at.to_owned() });
    }
    Ok(Chord { key, modifiers })
}

fn read_key(text: &str) -> Option<Key> {
    let mut characters = text.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return bare(character).then_some(Key::Char(character));
    }
    let named = NAMED.into_iter().find(|&key| match written(key) {
        Written::Named(name) => name.eq_ignore_ascii_case(text),
        Written::Character(_) | Written::Function(_) => false,
    });
    if named.is_some() {
        return named;
    }
    function_key(text).or_else(|| code_point(text))
}

/// `F` and a number from [`FUNCTION_KEYS`], written without a leading zero.
fn function_key(text: &str) -> Option<Key> {
    let digits = text.strip_prefix(['F', 'f'])?;
    let number: u8 = digits.parse().ok()?;
    let canonical = digits == number.to_string() && FUNCTION_KEYS.contains(&number);
    canonical.then_some(Key::F(number))
}

/// `U+` and four to six hexadecimal digits naming a character with no other way to be
/// written.
fn code_point(text: &str) -> Option<Key> {
    let digits = text
        .strip_prefix("U+")
        .or_else(|| text.strip_prefix("u+"))?;
    let sized = (4..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    if !sized {
        return None;
    }
    let character = char::from_u32(u32::from_str_radix(digits, 16).ok()?)?;
    (!bare(character) && character != ' ').then_some(Key::Char(character))
}

/// The modifiers a text names, joined by `+`, read from the field `at`. An empty text
/// names none.
pub fn read_modifiers(text: &str, at: &str) -> Result<Modifiers, Fault> {
    let mut modifiers = Modifiers::default();
    if text.is_empty() {
        return Ok(modifiers);
    }
    for name in text.split('+') {
        let Some(modifier) = Modifier::named(name) else {
            return Err(Fault::UnknownModifier { at: at.to_owned() });
        };
        let held = modifier.held(&mut modifiers);
        if *held {
            return Err(Fault::RepeatedModifier { at: at.to_owned() });
        }
        *held = true;
    }
    Ok(modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_modifiers() -> impl Iterator<Item = Modifiers> {
        (0..8u8).map(|bits| Modifiers {
            command: bits & 1 != 0,
            alt: bits & 2 != 0,
            shift: bits & 4 != 0,
        })
    }

    fn every_key() -> Vec<Key> {
        let characters = [
            'a',
            'z',
            'A',
            'Z',
            '0',
            '?',
            '/',
            '+',
            '[',
            '"',
            '\\',
            'é',
            'ß',
            '😀',
            ' ',
            '\t',
            '\n',
            '\u{0}',
            '\u{7f}',
            '\u{a0}',
            '\u{3000}',
            '\u{10ffff}',
        ];
        let mut keys: Vec<Key> = characters.into_iter().map(Key::Char).collect();
        keys.extend(NAMED);
        keys.extend(FUNCTION_KEYS.map(Key::F));
        keys
    }

    #[test]
    fn every_key_with_every_modifier_is_read_back_as_written_or_refused_by_the_shift_rule() {
        for key in every_key() {
            for modifiers in every_modifiers() {
                let chord = Chord { key, modifiers };
                let written = write_chord(&chord);
                let read = read(&written, "keys");
                let shifted = modifiers.shift && !modifiers.command && !modifiers.alt;
                if shifted && matches!(key, Key::Char(_)) {
                    let at = "keys[0]".to_owned();
                    assert_eq!(read, Err(Fault::ShiftedCharacter { at }), "{written}");
                } else {
                    assert_eq!(read, Ok(vec![chord]), "{written}");
                    assert_eq!(write(&[chord]), written);
                }
            }
        }
    }

    #[test]
    fn a_sequence_is_its_presses_in_order() {
        let plain = Modifiers::default();
        let command = Modifiers {
            command: true,
            ..plain
        };
        let redo = Modifiers {
            shift: true,
            ..command
        };
        let chord = |key, modifiers| Chord { key, modifiers };
        let read = read(
            " g f\tf  Cmd+Shift+z Space Home ? Cmd++ F12 U+00A0 ",
            "keys",
        );
        let expected = vec![
            chord(Key::Char('g'), plain),
            chord(Key::Char('f'), plain),
            chord(Key::Char('f'), plain),
            chord(Key::Char('z'), redo),
            chord(Key::Char(' '), plain),
            chord(Key::Home, plain),
            chord(Key::Char('?'), plain),
            chord(Key::Char('+'), command),
            chord(Key::F(12), plain),
            chord(Key::Char('\u{a0}'), plain),
        ];
        assert_eq!(read.as_deref(), Ok(expected.as_slice()));
        let written = "g f f Cmd+Shift+z Space Home ? Cmd++ F12 U+00A0";
        assert_eq!(write(&expected), written);
    }

    #[test]
    fn names_are_read_in_any_case_and_written_in_one() {
        let read = read("cmd+SHIFT+z pagedown space f3", "keys").unwrap();
        assert_eq!(write(&read), "Cmd+Shift+z PageDown Space F3");
    }

    #[test]
    fn what_is_not_a_press_is_refused_at_the_press() {
        let fault = |text: &str| read(text, "keys").unwrap_err();
        let at = |index: usize| format!("keys[{index}]");
        assert_eq!(fault("a Ctrl+z"), Fault::UnknownKey { at: at(1) });
        assert_eq!(fault("a b Shift+"), Fault::UnknownKey { at: at(2) });
        assert_eq!(fault("ab"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("F0"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("F25"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("F01"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("U+0061"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("U+0020"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("U+D800"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("\u{1}"), Fault::UnknownKey { at: at(0) });
        assert_eq!(fault("a \u{a0} b"), Fault::UnknownKey { at: at(1) });
        assert_eq!(fault("Cmd+cmd+z"), Fault::RepeatedModifier { at: at(0) });
        assert_eq!(fault("x Shift+a"), Fault::ShiftedCharacter { at: at(1) });
        assert_eq!(fault("Shift+Space"), Fault::ShiftedCharacter { at: at(0) });
        assert_eq!(fault(" \t "), Fault::NoKeys { at: "keys".into() });
        let many = vec!["a"; MAX_KEYS + 1].join(" ");
        let limit = MAX_KEYS;
        assert_eq!(
            fault(&many),
            Fault::TooMany {
                at: "keys".into(),
                limit
            }
        );
        assert_eq!(
            read(&vec!["a"; MAX_KEYS].join(" "), "keys").map(|keys| keys.len()),
            Ok(MAX_KEYS)
        );
        assert!(read("Shift+Tab Alt+Shift+a", "keys").is_ok());
    }

    #[test]
    fn modifiers_alone_are_named_joined_by_a_plus() {
        for modifiers in every_modifiers() {
            let written = write_modifiers(modifiers);
            assert_eq!(
                read_modifiers(&written, "modifiers"),
                Ok(modifiers),
                "{written}"
            );
        }
        let at = || "modifiers".to_owned();
        assert_eq!(
            read_modifiers("Cmd+Ctrl", "modifiers"),
            Err(Fault::UnknownModifier { at: at() })
        );
        assert_eq!(
            read_modifiers("Cmd+", "modifiers"),
            Err(Fault::UnknownModifier { at: at() })
        );
        assert_eq!(
            read_modifiers("alt+Alt", "modifiers"),
            Err(Fault::RepeatedModifier { at: at() })
        );
        assert_eq!(
            write_modifiers(Modifiers {
                command: true,
                alt: true,
                shift: true
            }),
            "Cmd+Alt+Shift"
        );
    }
}
