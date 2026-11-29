//! Authoritative single-stroke key parser, formatter, and shift normalization.
use super::*;
use anyhow::{bail, Result};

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
                '`' => Some('~'),
                '1' => Some('!'),
                '4' => Some('$'),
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
///
/// - Any single non-control character (`"a"`, `"<"`, `"("`, `"+"`, `" "`) parses as a literal
///   character press.
/// - Multi-character tokens parse optional `+`-separated modifier prefixes (`Ctrl`/`C`, `Alt`/`M`,
///   `Shift`/`S`, case-insensitive) followed by either a named key (`Enter`, `Esc`, `Tab`,
///   `BackTab`, `Backspace`/`Bksp`/`BS`, `Space`, `Up`/`Down`/`Left`/`Right`, `Home`, `End`,
///   `PageUp`/`PgUp`, `PageDown`/`PgDn`) or a single character (`"Alt+l"`, `"Ctrl+Shift+p"`,
///   `"Ctrl++"`).
pub fn parse_key_stroke(input: &str) -> Result<KeyEvent> {
    if input.is_empty() {
        bail!("Key stroke cannot be empty");
    }
    if input.chars().count() == 1 {
        let ch = input.chars().next().unwrap();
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
        let mut ch = rest.chars().next().unwrap();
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
        _ => bail!(
            "Unknown key stroke '{input}' (use single characters like \"g\", named keys like \"Enter\" / \"Alt+l\", or {{\"text\": \"...\"}})"
        ),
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
        KeyCode::Tab | KeyCode::BackTab => out.push_str("Tab"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chords_arrows_punctuation_and_named_keys() {
        let seq = KeySequence::from_steps([
            "Ctrl+p",
            "Ctrl+Shift+p",
            "Ctrl+P",
            "Ctrl+,",
            "Ctrl+Shift+,",
            "Ctrl+?",
            "Alt+Backspace",
            "Alt+Left",
            "Alt+Shift+Right",
            "Alt+H",
            "Shift+Enter",
            "Shift+Tab",
            "<",
            ">",
            "(",
            ")",
            "+",
            "Ctrl++",
        ])
        .unwrap();
        let events: Vec<KeyEvent> = seq.events().collect();
        assert_eq!(
            events,
            vec![
                KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
                KeyEvent::new(
                    KeyCode::Char('P'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                ),
                KeyEvent::new(
                    KeyCode::Char('P'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                ),
                KeyEvent::new(KeyCode::Char(','), KeyModifiers::CONTROL),
                KeyEvent::new(
                    KeyCode::Char(','),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                ),
                KeyEvent::new(
                    KeyCode::Char('?'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                ),
                KeyEvent::new(KeyCode::Backspace, KeyModifiers::ALT),
                KeyEvent::new(KeyCode::Left, KeyModifiers::ALT),
                KeyEvent::new(KeyCode::Right, KeyModifiers::ALT | KeyModifiers::SHIFT),
                KeyEvent::new(KeyCode::Char('H'), KeyModifiers::ALT | KeyModifiers::SHIFT),
                KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
                KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
                KeyEvent::new(KeyCode::Char('<'), KeyModifiers::NONE),
                KeyEvent::new(KeyCode::Char('>'), KeyModifiers::NONE),
                KeyEvent::new(KeyCode::Char('('), KeyModifiers::NONE),
                KeyEvent::new(KeyCode::Char(')'), KeyModifiers::NONE),
                KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE),
                KeyEvent::new(KeyCode::Char('+'), KeyModifiers::CONTROL),
            ]
        );
    }

    #[test]
    fn rejects_unknown_strokes_modifiers_and_extra_fields() {
        assert!(parse_key_stroke("").is_err());
        assert!(parse_key_stroke("Entr").is_err());
        assert!(parse_key_stroke("ga").is_err());
        assert!(parse_key_stroke("Foo+a").is_err());
        assert!(parse_key_stroke("Ctrl+").is_err());
        assert!(parse_key_stroke("\n").is_err());
        assert!(serde_json::from_str::<KeySequence>(r#"["Entr"]"#).is_err());
        assert!(serde_json::from_str::<KeySequence>(r#"[{"text":"hi","extra":1}]"#).is_err());
        assert!(serde_json::from_str::<KeySequence>(r#"[{"key":"z","bad":1}]"#).is_err());
        assert!(serde_json::from_str::<KeySequence>(r#"[{"text":"a\nb"}]"#).is_err());
    }

    #[test]
    fn serde_round_trips_strokes_text_and_events() {
        let json = r#"["g","a","<","(",{"text":"Hi!"},"Enter",{"key":"z","kind":"press"},{"key":"z","kind":"release"}]"#;
        let seq: KeySequence = serde_json::from_str(json).unwrap();
        assert_eq!(seq.len(), 10);
        assert!(!seq.decoded()[0].sustain);
        assert!(seq.decoded()[8].sustain);
        assert_eq!(seq.decoded()[8].event.kind, KeyEventKind::Press);
        assert!(seq.decoded()[9].sustain);
        assert_eq!(seq.decoded()[9].event.kind, KeyEventKind::Release);

        let serialized = serde_json::to_string(&seq).unwrap();
        let reparsed: KeySequence = serde_json::from_str(&serialized).unwrap();
        assert_eq!(reparsed, seq);
    }
}
