//! Frontend-neutral keyboard input types and zero-delimiter key-step wire protocol.
//!
//! `cadence-gui` (from `winit`) and scripted/protocol hosts translate native
//! key events or [`KeyStep`] lists into these types before handing them to `App`.
use crate::input::{format_key_stroke, parse_key_stroke};
use anyhow::{bail, Result};
use std::ops::{BitAnd, BitOr, BitOrAssign};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Delete,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1 << 0);
    pub const CONTROL: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);

    pub fn from_flags(shift: bool, control: bool, alt: bool) -> Self {
        let mut result = Self::NONE;
        for (held, flag) in [
            (shift, Self::SHIFT),
            (control, Self::CONTROL),
            (alt, Self::ALT),
        ] {
            if held {
                result |= flag;
            }
        }
        result
    }

    pub(crate) fn prefix(self) -> String {
        let mut prefix = String::new();
        for (flag, name) in [
            (Self::CONTROL, "Ctrl+"),
            (Self::ALT, "Alt+"),
            (Self::SHIFT, "Shift+"),
        ] {
            if self.contains(flag) {
                prefix.push_str(name);
            }
        }
        prefix
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

impl BitOr for KeyModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for KeyModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for KeyModifiers {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyEventKind {
    #[default]
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
    pub kind: KeyEventKind,
}

impl KeyEvent {
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self {
            code,
            modifiers,
            kind: KeyEventKind::Press,
        }
    }

    pub const fn new_with_kind(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Self {
        Self {
            code,
            modifiers,
            kind,
        }
    }
}

/// One element of a zero-delimiter [`KeySequence`].
///
/// Every ASCII character — including `<`, `>`, `(`, `)`, `[`, `]`, `{`, `}` — is free for
/// Cadence's keyboard grammar because strokes are discrete elements rather than bracket-delimited
/// substrings:
/// - `"g"`, `"<"`, `"("`, `" "` → literal character press
/// - `"Enter"`, `"Esc"`, `"Alt+l"`, `"Ctrl+Shift+p"` → named key or `+`-separated chord
/// - `{ "text": "Shared Ground" }` → literal character presses typed verbatim
/// - `{ "key": "z", "kind": "press" | "repeat" | "release" }` → explicit sustained key event
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyStep {
    /// A single literal character or `+`-separated named key / chord.
    Stroke(String),
    /// A literal run of printable characters pressed in order.
    Text { text: String },
    /// An explicit key event with `press`, `repeat`, or `release` semantics.
    Event { key: String, kind: KeyEventKind },
}

impl KeyStep {
    pub fn stroke(stroke: impl Into<String>) -> Self {
        Self::Stroke(stroke.into())
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn event(key: impl Into<String>, kind: KeyEventKind) -> Self {
        Self::Event {
            key: key.into(),
            kind,
        }
    }
}

impl From<&str> for KeyStep {
    fn from(value: &str) -> Self {
        Self::Stroke(value.to_owned())
    }
}

impl From<String> for KeyStep {
    fn from(value: String) -> Self {
        Self::Stroke(value)
    }
}

/// One validated key event decoded from a [`KeyStep`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodedKey {
    pub event: KeyEvent,
    /// True when decoded from [`KeyStep::Event`], sustaining held Jam notes until `Release`.
    pub sustain: bool,
}

/// Validated sequence of decoded keyboard events.
///
/// Deserializes from a JSON array of [`KeyStep`] items and validates every stroke strictly at
/// decode time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySequence(pub Vec<DecodedKey>);

impl KeySequence {
    pub fn from_steps<I, S>(steps: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<KeyStep>,
    {
        let mut decoded = Vec::new();
        for step in steps {
            match step.into() {
                KeyStep::Stroke(stroke) => {
                    let event = parse_key_stroke(&stroke)?;
                    decoded.push(DecodedKey {
                        event,
                        sustain: false,
                    });
                }
                KeyStep::Text { text } => {
                    for ch in text.chars() {
                        if ch.is_control() {
                            bail!(
                                "Control character U+{:04X} is not allowed in text steps; use named key strokes such as \"Enter\" or \"Tab\"",
                                ch as u32
                            );
                        }
                        decoded.push(DecodedKey {
                            event: KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
                            sustain: false,
                        });
                    }
                }
                KeyStep::Event { key, kind } => {
                    let mut event = parse_key_stroke(&key)?;
                    event.kind = kind;
                    decoded.push(DecodedKey {
                        event,
                        sustain: true,
                    });
                }
            }
        }
        Ok(Self(decoded))
    }

    pub fn decoded(&self) -> &[DecodedKey] {
        &self.0
    }

    pub fn events(&self) -> impl Iterator<Item = KeyEvent> + '_ {
        self.0.iter().map(|k| k.event)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl TryFrom<Vec<KeyStep>> for KeySequence {
    type Error = String;

    fn try_from(steps: Vec<KeyStep>) -> std::result::Result<Self, Self::Error> {
        Self::from_steps(steps).map_err(|err| format!("{err:#}"))
    }
}

impl From<KeySequence> for Vec<KeyStep> {
    fn from(sequence: KeySequence) -> Self {
        sequence
            .0
            .into_iter()
            .map(|decoded| {
                let stroke = format_key_stroke(decoded.event.code, decoded.event.modifiers);
                if decoded.sustain || decoded.event.kind != KeyEventKind::Press {
                    KeyStep::Event {
                        key: stroke,
                        kind: decoded.event.kind,
                    }
                } else {
                    KeyStep::Stroke(stroke)
                }
            })
            .collect()
    }
}

impl From<KeyEvent> for DecodedKey {
    fn from(event: KeyEvent) -> Self {
        Self {
            event,
            sustain: true,
        }
    }
}
