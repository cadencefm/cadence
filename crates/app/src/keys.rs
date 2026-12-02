//! Frontend-neutral keyboard input types and zero-delimiter [`KeySequence`] protocol.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::ops::{BitAnd, BitOr, BitOrAssign};

/// Compass direction used across Cluster roaming, sector commits, and attach chords.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompassDir {
    North,
    West,
    East,
    South,
}

impl CompassDir {
    pub const ALL: [Self; 4] = [Self::North, Self::West, Self::East, Self::South];

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::North => "North",
            Self::West => "West",
            Self::East => "East",
            Self::South => "South",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Backspace,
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

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[inline]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    #[inline]
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self {
            code,
            modifiers,
            kind: KeyEventKind::Press,
        }
    }

    #[inline]
    pub const fn new_with_kind(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Self {
        Self {
            code,
            modifiers,
            kind,
        }
    }

    /// Plain character press without `Ctrl` or `Alt` modifiers (after shift normalization).
    #[inline]
    pub fn plain_char(self) -> Option<char> {
        if self
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        match self.code {
            KeyCode::Char(c) => Some(c),
            _ => None,
        }
    }

    #[inline]
    pub fn is_space(self) -> bool {
        self.code == KeyCode::Char(' ')
            && !self
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    }

    #[inline]
    pub fn is_ctrl_shift_j(self) -> bool {
        self.modifiers
            .contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
            && matches!(self.code, KeyCode::Char('j' | 'J'))
    }

    #[inline]
    pub fn is_ctrl_shift_p(self) -> bool {
        self.modifiers
            .contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
            && matches!(self.code, KeyCode::Char('p' | 'P'))
    }

    /// Map unshifted `h/j/k/l` or arrow keys onto [`CompassDir`].
    pub fn compass_roam(self) -> Option<CompassDir> {
        if self
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        if self.modifiers.contains(KeyModifiers::SHIFT) {
            return None;
        }
        match self.code {
            KeyCode::Char('h') | KeyCode::Left => Some(CompassDir::West),
            KeyCode::Char('j') | KeyCode::Down => Some(CompassDir::South),
            KeyCode::Char('k') | KeyCode::Up => Some(CompassDir::North),
            KeyCode::Char('l') | KeyCode::Right => Some(CompassDir::East),
            _ => None,
        }
    }

    /// Map shifted `H/J/K/L` or `Shift+Arrow` onto [`CompassDir`].
    pub fn compass_commit(self) -> Option<CompassDir> {
        if self
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        match (self.code, self.modifiers.contains(KeyModifiers::SHIFT)) {
            (KeyCode::Char('H'), _) | (KeyCode::Left, true) => Some(CompassDir::West),
            (KeyCode::Char('J'), _) | (KeyCode::Down, true) => Some(CompassDir::South),
            (KeyCode::Char('K'), _) | (KeyCode::Up, true) => Some(CompassDir::North),
            (KeyCode::Char('L'), _) | (KeyCode::Right, true) => Some(CompassDir::East),
            _ => None,
        }
    }
}

/// Normalize bare `Shift + char` hardware events into shifted ASCII characters.
pub fn normalize_shifted_key(mut key: KeyEvent) -> KeyEvent {
    if key.modifiers.contains(KeyModifiers::SHIFT)
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        if let KeyCode::Char(c) = key.code {
            let mapped = match c {
                '/' => Some('?'),
                '=' => Some('+'),
                ',' => Some('<'),
                '.' => Some('>'),
                ';' => Some(':'),
                '[' => Some('{'),
                ']' => Some('}'),
                '\\' => Some('|'),
                '`' => Some('~'),
                '1' => Some('!'),
                '2' => Some('@'),
                '3' => Some('#'),
                '4' => Some('$'),
                '5' => Some('%'),
                '6' => Some('^'),
                '7' => Some('&'),
                '8' => Some('*'),
                c if c.is_ascii_lowercase() => Some(c.to_ascii_uppercase()),
                _ => None,
            };
            if let Some(ch) = mapped {
                key.code = KeyCode::Char(ch);
            }
        }
    }
    key
}

/// Parse one discrete keystroke or `+`-separated chord into a [`KeyEvent`].
pub fn parse_key_stroke(input: &str) -> Result<KeyEvent> {
    if input.is_empty() {
        bail!("Key stroke cannot be empty");
    }
    if input.chars().count() == 1 {
        let ch = input.chars().next().expect("verified len == 1");
        if ch.is_control() {
            bail!(
                "Control character U+{:04X} must use a named key stroke (e.g. \"Enter\", \"Tab\", \"Esc\")",
                ch as u32
            );
        }
        return Ok(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }

    let mut mods = KeyModifiers::NONE;
    let mut rest = input;
    while rest.chars().count() > 1 {
        let Some(plus_idx) = rest.find('+') else {
            break;
        };
        let prefix = &rest[..plus_idx];
        let modifier = match prefix.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "c" => KeyModifiers::CONTROL,
            "alt" | "meta" | "m" => KeyModifiers::ALT,
            "shift" | "s" => KeyModifiers::SHIFT,
            _ => bail!(
                "Unknown modifier '{prefix}' in key stroke '{input}' (expected Ctrl, Alt, or Shift)"
            ),
        };
        mods |= modifier;
        rest = &rest[plus_idx + 1..];
        if rest.is_empty() {
            bail!("Missing key name after '+' in key stroke '{input}'");
        }
    }

    if rest.chars().count() == 1 {
        let mut ch = rest.chars().next().expect("verified len == 1");
        if ch.is_control() {
            bail!(
                "Control character U+{:04X} is not valid in key stroke '{input}'",
                ch as u32
            );
        }
        if mods.contains(KeyModifiers::SHIFT) && ch.is_ascii_lowercase() {
            ch = ch.to_ascii_uppercase();
        } else if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && (ch.is_ascii_uppercase() || matches!(ch, '?' | '<'))
        {
            mods |= KeyModifiers::SHIFT;
        }
        return Ok(KeyEvent::new(KeyCode::Char(ch), mods));
    }

    let code = match rest.to_ascii_lowercase().as_str() {
        "enter" | "return" | "cr" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => {
            if mods == KeyModifiers::SHIFT {
                KeyCode::BackTab
            } else {
                KeyCode::Tab
            }
        }
        "backtab" => {
            mods |= KeyModifiers::SHIFT;
            KeyCode::BackTab
        }
        "backspace" | "bksp" | "bs" => KeyCode::Backspace,
        "space" => KeyCode::Char(' '),
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "page-up" | "pgup" => KeyCode::PageUp,
        "pagedown" | "page-down" | "pgdown" => KeyCode::PageDown,
        _ => bail!("Unknown key stroke '{input}'"),
    };
    Ok(KeyEvent::new(code, mods))
}

/// Format a `(KeyCode, KeyModifiers)` pair back into a canonical stroke token.
pub fn format_key_stroke(code: KeyCode, modifiers: KeyModifiers) -> String {
    if modifiers.is_empty() {
        return match code {
            KeyCode::Char(ch) => ch.to_string(),
            KeyCode::Enter => "Enter".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Backspace => "Backspace".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::BackTab => "BackTab".into(),
            KeyCode::Up => "Up".into(),
            KeyCode::Down => "Down".into(),
            KeyCode::Left => "Left".into(),
            KeyCode::Right => "Right".into(),
            KeyCode::Home => "Home".into(),
            KeyCode::End => "End".into(),
            KeyCode::PageUp => "PageUp".into(),
            KeyCode::PageDown => "PageDown".into(),
        };
    }

    let mut out = String::new();
    if modifiers.contains(KeyModifiers::CONTROL) {
        out.push_str("Ctrl+");
    }
    if modifiers.contains(KeyModifiers::ALT) {
        out.push_str("Alt+");
    }
    if modifiers.contains(KeyModifiers::SHIFT) {
        out.push_str("Shift+");
    }
    match code {
        KeyCode::Char(' ') => out.push_str("Space"),
        KeyCode::Char(ch) => out.push(ch),
        KeyCode::Enter => out.push_str("Enter"),
        KeyCode::Esc => out.push_str("Esc"),
        KeyCode::Backspace => out.push_str("Backspace"),
        KeyCode::Tab => out.push_str("Tab"),
        KeyCode::BackTab => {
            if modifiers == KeyModifiers::SHIFT {
                out.push_str("Tab");
            } else {
                out.push_str("BackTab");
            }
        }
        KeyCode::Up => out.push_str("Up"),
        KeyCode::Down => out.push_str("Down"),
        KeyCode::Left => out.push_str("Left"),
        KeyCode::Right => out.push_str("Right"),
        KeyCode::Home => out.push_str("Home"),
        KeyCode::End => out.push_str("End"),
        KeyCode::PageUp => out.push_str("PageUp"),
        KeyCode::PageDown => out.push_str("PageDown"),
    }
    out
}

/// One element of a zero-delimiter [`KeySequence`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum KeyStep {
    Stroke(String),
    Text {
        text: String,
    },
    Event {
        key: String,
        #[serde(default)]
        kind: KeyEventKind,
    },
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

/// Validated sequence of decoded keyboard events (`Vec<KeyStep>` wire format).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<KeyStep>", into = "Vec<KeyStep>")]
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
                                "Control character U+{:04X} is not allowed in text steps",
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

    #[inline]
    pub fn decoded(&self) -> &[DecodedKey] {
        &self.0
    }

    #[inline]
    pub fn events(&self) -> impl Iterator<Item = KeyEvent> + '_ {
        self.0.iter().map(|k| k.event)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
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
