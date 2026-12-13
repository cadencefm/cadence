//! Local commands run after the shared list filter has handled text and navigation.
//! Letter case matters, e.g. a sample reload and a library rescan are different gestures.
use super::{bindings::ubind, dialog, ScopedBinding, ShortcutHint, ShortcutIndex, Unscoped};
use crate::state::ActiveOverlay;
use crate::{FileHubTab, KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BrowserScope {
    Samples,
    Presets,
    Grooves,
    Files(FileHubTab),
    AuditionPicker,
}

impl BrowserScope {
    pub(super) fn active(view: &super::CommandView<'_>) -> Option<Self> {
        match view.editor.overlays().top()? {
            ActiveOverlay::Browser(browser) if !browser.input.searching() => Some(Self::Samples),
            ActiveOverlay::PresetBrowser(browser) if !browser.list.searching() => {
                Some(Self::Presets)
            }
            ActiveOverlay::GrooveBrowser(browser) if !browser.list.searching() => {
                Some(Self::Grooves)
            }
            ActiveOverlay::Picker(picker)
                if picker
                    .audition(view.playback.document().project(), view.editor.workspace())
                    .is_some() =>
            {
                Some(Self::AuditionPicker)
            }
            ActiveOverlay::FileHub(hub)
                if !hub.input.searching() && hub.editing_field.is_none() && !hub.editing_export =>
            {
                Some(Self::Files(hub.tab))
            }
            _ => None,
        }
    }
}

fn label<V: Copy + Eq>(table: &'static [ScopedBinding<Unscoped, V>], verb: V) -> Option<String> {
    let code = table
        .iter()
        .find(|binding| {
            binding.verb == verb
                && dialog::resolve_unscoped(table, KeyEvent::new(binding.key, KeyModifiers::NONE))
                    == Some(verb)
        })?
        .key;
    Some(match code {
        KeyCode::Char(c) if c != ' ' => c.to_string(),
        KeyCode::Backspace => "Bksp".into(),
        _ => dialog::label(code),
    })
}

/// Define local actions and their ordered aliases once for dispatch and presentation.
macro_rules! local_verbs {
    ($name:ident, $scope:pat, { $($verb:ident => ($repeat:literal, $($code:expr),+)),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum $name { $($verb),+ }

        impl $name {
            const BINDINGS: &'static [ScopedBinding<Unscoped, Self>] = &[
                $($(ubind($code, Self::$verb, $repeat),)+)+
            ];

            pub(crate) fn resolve(key: KeyEvent) -> Option<Self> {
                dialog::resolve_unscoped(Self::BINDINGS, key)
            }
        }

        impl ShortcutHint for $name {
            fn lookup(self, index: &ShortcutIndex) -> Option<String> {
                if matches!(index.browser?, $scope) {
                    label(Self::BINDINGS, self)
                } else {
                    None
                }
            }
        }
    };
}

use KeyCode::Char;
local_verbs!(SampleVerb, BrowserScope::Samples, {
    Audition => (false, Char('A'), Char('a')),
    Reload => (false, Char('r')),
    Rescan => (false, Char('R')),
});
local_verbs!(PresetVerb, BrowserScope::Presets, {
    PreviousCategory => (true, KeyCode::Left, dialog::BACK),
    NextCategory => (true, KeyCode::Right, dialog::ADVANCE),
    Save => (false, Char('s')),
    Reload => (false, Char('R')),
    Audition => (false, Char('A'), Char('a')),
});
impl PresetVerb {
    pub(super) fn primary_label(self) -> Option<String> {
        label(Self::BINDINGS, self)
    }
}
local_verbs!(GrooveVerb, BrowserScope::Grooves, {
    Save => (false, Char('s')),
    Fork => (false, Char('f')),
    LoadBank => (false, Char('o')),
});
local_verbs!(PickerVerb, BrowserScope::AuditionPicker, {
    Audition => (false, Char('A'), Char('a')),
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileVerb {
    PreviousTab,
    NextTab,
    Reload,
    Home,
    Project,
    Parent,
    Open,
}

impl FileVerb {
    const BINDINGS: &'static [ScopedBinding<Unscoped, Self>] = &[
        ubind(KeyCode::Left, Self::PreviousTab, true),
        ubind(KeyCode::Right, Self::NextTab, true),
        ubind(Char('R'), Self::Reload, false),
        ubind(Char('~'), Self::Home, false),
        ubind(Char('.'), Self::Project, false),
        ubind(KeyCode::Backspace, Self::Parent, true),
        ubind(dialog::ACCEPT, Self::Open, false),
    ];

    fn enabled(self, tab: FileHubTab) -> bool {
        match self {
            Self::PreviousTab | Self::NextTab | Self::Open => tab.is_list_tab(),
            Self::Reload => tab == FileHubTab::Import,
            Self::Home | Self::Project | Self::Parent => tab.has_dir_browser(),
        }
    }

    pub(crate) fn resolve(tab: FileHubTab, key: KeyEvent) -> Option<Self> {
        dialog::resolve_unscoped(Self::BINDINGS, key).filter(|verb| verb.enabled(tab))
    }

    pub(super) fn primary_label(self) -> Option<String> {
        label(Self::BINDINGS, self)
    }
}
impl ShortcutHint for FileVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let BrowserScope::Files(tab) = index.browser? else {
            return None;
        };
        label(Self::BINDINGS, self).filter(|_| self.enabled(tab))
    }
}

pub(crate) const SYSTEM_DIALOG: KeyCode = Char('F');
pub(crate) const PLAY: KeyCode = Char(' ');

pub(crate) fn system_dialog_hint() -> String {
    dialog::label(SYSTEM_DIALOG)
}
pub(crate) fn play_hint() -> String {
    dialog::label(PLAY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_key_stroke, KeyEventKind};

    #[test]
    fn sample_reload_and_rescan_preserve_case_and_reject_key_repeats() {
        for verb in [SampleVerb::Reload, SampleVerb::Rescan] {
            let label = label(SampleVerb::BINDINGS, verb).unwrap();
            let mut key = parse_key_stroke(&label).unwrap();
            assert_eq!(SampleVerb::resolve(key), Some(verb));
            key.kind = KeyEventKind::Repeat;
            assert_eq!(SampleVerb::resolve(key), None);
        }
        let mut next = parse_key_stroke("Tab").unwrap();
        next.kind = KeyEventKind::Repeat;
        assert_eq!(PresetVerb::resolve(next), Some(PresetVerb::NextCategory));
    }
}
