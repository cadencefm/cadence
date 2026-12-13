//! Shared modal actions. Handlers match the key constants and presenters
//! request the action label. Character input stays with the text editor.
use super::{resolve_scoped_binding, ScopedBinding, Unscoped};
use crate::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

pub(crate) fn label(code: KeyCode) -> String {
    super::shortcuts::key_label(code, KeyModifiers::NONE)
}

macro_rules! dialog_actions {
    ($($action:ident => $binding:ident = $code:expr),+ $(,)?) => {
        $(pub(crate) const $binding: KeyCode = $code;)+

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum DialogAction { $($action),+ }

        impl DialogAction {
            pub(crate) fn label(self)->String {
                label(match self {$(Self::$action=>$binding),+})
            }
        }
    };
}

dialog_actions! {
    Accept => ACCEPT = KeyCode::Enter,
    Cancel => CANCEL = KeyCode::Esc,
    Previous => PREVIOUS = KeyCode::Up,
    Next => NEXT = KeyCode::Down,
    Advance => ADVANCE = KeyCode::Tab,
    Back => BACK = KeyCode::BackTab,
    Filter => FILTER = KeyCode::Char('/'),
    Reset => RESET = KeyCode::Char('0'),
    Exact => EXACT = KeyCode::Char('='),
}

/// Non-numeric alternatives remain available where digits select a choice
/// or reset the active control. Text editors claim printable input first.
pub(crate) const FIRST_ROW: KeyCode = KeyCode::Char('g');
pub(crate) const LAST_ROW: KeyCode = KeyCode::End;
pub(crate) const LAST_ROW_ALIAS: KeyCode = KeyCode::Char('G');
pub(crate) const SCROLL_TOP: KeyCode = KeyCode::Char('0');

impl DialogAction {
    pub(crate) fn rows() -> String {
        format!("{}/{}", Self::Previous.label(), Self::Next.label())
    }
    pub(crate) fn cycle() -> String {
        format!("{} {}", Self::rows(), Self::Advance.label())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProvenanceAction {
    Close,
    Previous,
    Next,
    Source,
    Local,
    Rack,
    TogglePlay,
}

/// Modal actions leave text input, modifier chords and key release to the other responders.
pub(super) fn resolve_unscoped<V: Copy>(
    table: &'static [ScopedBinding<Unscoped, V>],
    key: KeyEvent,
) -> Option<V> {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        || key.kind == KeyEventKind::Release
    {
        return None;
    }
    let binding = resolve_scoped_binding(table, (), key.code)?;
    (binding.repeatable || key.kind == KeyEventKind::Press).then_some(binding.verb)
}

impl ProvenanceAction {
    const BINDINGS: &'static [ScopedBinding<Unscoped, Self>] = &[
        super::bindings::ubind(CANCEL, Self::Close, false),
        super::bindings::ubind(KeyCode::Backspace, Self::Close, false),
        super::bindings::ubind(PREVIOUS, Self::Previous, true),
        super::bindings::ubind(NEXT, Self::Next, true),
        super::bindings::ubind(ACCEPT, Self::Source, false),
        super::bindings::ubind(KeyCode::Char('s'), Self::Source, false),
        super::bindings::ubind(KeyCode::Char('o'), Self::Local, false),
        super::bindings::ubind(KeyCode::Char('i'), Self::Rack, false),
        super::bindings::ubind(KeyCode::Char(' '), Self::TogglePlay, false),
    ];

    pub(crate) fn resolve(key: KeyEvent) -> Option<Self> {
        resolve_unscoped(Self::BINDINGS, key)
    }

    pub(crate) fn hints() -> impl Iterator<Item = (String, &'static str)> {
        use ProvenanceAction::*;
        [
            (&[Previous, Next][..], "source row"),
            (&[Source], "follow source"),
            (&[Local], "local occurrence"),
            (&[Rack], "rack"),
            (&[Close], "back"),
        ]
        .into_iter()
        .filter_map(|(verbs, text)| {
            let keys = Self::BINDINGS
                .iter()
                .filter(|b| {
                    verbs.contains(&b.verb)
                        && Self::resolve(KeyEvent::new(b.key, KeyModifiers::NONE)) == Some(b.verb)
                })
                .map(|b| label(b.key))
                .collect::<Vec<_>>();
            (!keys.is_empty()).then(|| (keys.join(" / "), text))
        })
    }
}

/// Always-editing search fields consume printable input before workspace shortcuts.
pub(crate) enum SearchKey {
    Move(isize),
    Accept,
    Cancel,
    Clear,
    Backspace,
    Type(char),
}

impl SearchKey {
    pub(crate) fn resolve(key: KeyEvent) -> Option<Self> {
        if key.kind == KeyEventKind::Release || key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        if key.code == CANCEL {
            return Some(Self::Cancel);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                super::CLEAR_TEXT => Some(Self::Clear),
                KeyCode::Char('n') => Some(Self::Move(1)),
                KeyCode::Char('p') => Some(Self::Move(-1)),
                _ => None,
            };
        }
        match key.code {
            NEXT | ADVANCE => Some(Self::Move(1)),
            PREVIOUS | BACK => Some(Self::Move(-1)),
            ACCEPT if key.kind == KeyEventKind::Press => Some(Self::Accept),
            KeyCode::Backspace => Some(Self::Backspace),
            KeyCode::Char(c) if !c.is_control() => Some(Self::Type(c)),
            _ => None,
        }
    }
}
