//! Performance keyboard commands and their labels. The lane and section rows
//! are shared by Jam and the momentary Alt layer.
use super::bindings::ubind;
use super::{dialog, resolve_scoped_binding, ScopedBinding, Unscoped};
use crate::{KeyCode, KeyModifiers, LANE_KEYS, SECTION_KEYS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JamVerb {
    Leave,
    Play,
    CancelQueued,
    ToggleLoop,
    Fire,
    PreviousBank,
    NextBank,
    Palette,
    Help,
    Octave(i8),
}

impl JamVerb {
    const BINDINGS: &'static [ScopedBinding<Unscoped, Self>] = &[
        ubind(dialog::CANCEL, Self::Leave, false),
        ubind(KeyCode::Char(' '), Self::Play, false),
        ubind(KeyCode::Backspace, Self::CancelQueued, false),
        ubind(KeyCode::Char('\\'), Self::ToggleLoop, false),
        ubind(dialog::ACCEPT, Self::Fire, false),
        ubind(dialog::BACK, Self::PreviousBank, false),
        ubind(dialog::ADVANCE, Self::NextBank, false),
        ubind(KeyCode::Char('`'), Self::Palette, false),
        ubind(KeyCode::Char('?'), Self::Help, false),
        ubind(KeyCode::Char('<'), Self::Octave(-1), false),
        ubind(KeyCode::Char('>'), Self::Octave(1), false),
    ];

    pub(crate) fn resolve(key: KeyCode) -> Option<Self> {
        resolve_scoped_binding(Self::BINDINGS, (), key).map(|b| b.verb)
    }

    pub(crate) fn label(self) -> String {
        super::shortcuts::modal_hint(Self::BINDINGS, (), self).unwrap_or_default()
    }

    pub(crate) fn octave_keys() -> String {
        format!("{}/{}", Self::Octave(-1).label(), Self::Octave(1).label())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiveVerb {
    Stage,
    Mute,
    Solo,
    Release,
    Keep,
}

impl LiveVerb {
    const BINDINGS: &'static [ScopedBinding<Unscoped, Self>] = &[
        ubind(dialog::ACCEPT, Self::Stage, false),
        ubind(KeyCode::Char('m'), Self::Mute, false),
        ubind(KeyCode::Char('s'), Self::Solo, false),
        ubind(KeyCode::Char('x'), Self::Release, false),
        ubind(KeyCode::Char('c'), Self::Keep, false),
    ];

    pub(crate) fn resolve(key: KeyCode) -> Option<Self> {
        resolve_scoped_binding(Self::BINDINGS, (), key).map(|b| b.verb)
    }

    pub(crate) fn label(self) -> String {
        Self::BINDINGS
            .iter()
            .find(|b| b.verb == self)
            .map(|b| crate::format_key_stroke(b.key, KeyModifiers::ALT))
            .unwrap_or_default()
    }

    pub(crate) fn group(verbs: &[Self]) -> String {
        let mut codes = verbs
            .iter()
            .filter_map(|v| Self::BINDINGS.iter().find(|b| b.verb == *v).map(|b| b.key));
        let Some(first) = codes.next() else {
            return String::new();
        };
        let mut label = crate::format_key_stroke(first, KeyModifiers::ALT);
        for code in codes {
            label.push('/');
            label.push_str(&crate::format_key_stroke(code, KeyModifiers::NONE));
        }
        label
    }
}

/// Launchable parts use the first nine section keys while the lane layer is open.
pub(crate) const PART_KEYS: &[char] = SECTION_KEYS.split_at(SECTION_KEYS.len() - 1).0;

fn span(keys: &[char], mods: KeyModifiers) -> String {
    match (keys.first(), keys.last()) {
        (Some(&start), Some(end)) => format!(
            "{}–{end}",
            crate::format_key_stroke(KeyCode::Char(start), mods)
        ),
        _ => String::new(),
    }
}

pub(crate) fn parts() -> String {
    span(PART_KEYS, KeyModifiers::NONE)
}
pub(crate) fn sections(mods: KeyModifiers) -> String {
    span(&SECTION_KEYS, mods)
}
pub(crate) fn lanes(mods: KeyModifiers) -> String {
    span(&LANE_KEYS, mods)
}
pub(crate) fn notes() -> String {
    span(crate::input::NOTE_KEYS, KeyModifiers::NONE)
}
