//! Performance keyboard commands and their labels. The lane and section rows
//! are shared by Jam and the momentary Alt layer.
use super::bindings::ubind;
use super::{dialog, resolve_scoped_binding, ScopedBinding, ShiftScope, Unscoped};
use crate::{KeyCode, KeyEvent, KeyModifiers, LANE_KEYS, SECTION_KEYS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JamVerb {
    Leave,
    Play,
    PauseAndFade,
    CancelQueued,
    ToggleLoop,
    Fire,
    PreviousBank,
    NextBank,
    Palette,
    Help,
    Octave(i8),
}

const fn jam(key: KeyCode, verb: JamVerb) -> ScopedBinding<ShiftScope, JamVerb> {
    ScopedBinding {
        scope: ShiftScope { shifted: false },
        key,
        verb,
        repeatable: false,
    }
}

const fn jam_shift(key: KeyCode, verb: JamVerb) -> ScopedBinding<ShiftScope, JamVerb> {
    ScopedBinding {
        scope: ShiftScope { shifted: true },
        ..jam(key, verb)
    }
}

impl JamVerb {
    const BINDINGS: &'static [ScopedBinding<ShiftScope, Self>] = &[
        jam(dialog::CANCEL, Self::Leave),
        jam(KeyCode::Char(' '), Self::Play),
        jam_shift(KeyCode::Char(' '), Self::PauseAndFade),
        jam(KeyCode::Backspace, Self::CancelQueued),
        jam(KeyCode::Char('\\'), Self::ToggleLoop),
        jam(dialog::ACCEPT, Self::Fire),
        jam(dialog::BACK, Self::PreviousBank),
        jam(dialog::ADVANCE, Self::NextBank),
        jam(KeyCode::Char('`'), Self::Palette),
        jam(KeyCode::Char('?'), Self::Help),
        jam(KeyCode::Char('<'), Self::Octave(-1)),
        jam(KeyCode::Char('>'), Self::Octave(1)),
    ];

    pub(crate) fn resolve(key: KeyEvent) -> Option<Self> {
        let shifted = key.modifiers.contains(KeyModifiers::SHIFT);
        resolve_scoped_binding(Self::BINDINGS, shifted, key.code).map(|b| b.verb)
    }

    pub(crate) fn label(self) -> String {
        [false, true]
            .into_iter()
            .find_map(|shifted| super::shortcuts::modal_hint(Self::BINDINGS, shifted, self))
            .unwrap_or_default()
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
