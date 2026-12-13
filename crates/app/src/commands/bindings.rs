//! Declarative scoped keybinding tables for the Modeless Bimanual Left-Hand Cluster,
//! Full CUA shortcuts (`Cmd` on macOS & `Ctrl` cross-platform), and Modal Sheets.

use super::dialog;
use super::{
    resolve_scoped_binding, ChordContext, ChordMod, ChordScope, ChordSpec, ConfirmVerb,
    FileHubExportVerb, FileHubSaveVerb, HelpVerb, InspectVerb, NormalScope, NormalSpec, NormalVerb,
    OverlayModeSet, OverlaySubMode, PropertyMove, PropertyVerb, ScopeSet, ScopedBinding,
    SettingsVerb, StudioCommand, Unscoped,
};
use crate::{DeckKind, KeyCode, KeyEvent, KeyModifiers};

const fn ch(c: char) -> KeyCode {
    KeyCode::Char(c)
}

const fn sbind<S: Copy, V: Copy>(
    scope: S,
    key: KeyCode,
    verb: V,
    repeatable: bool,
) -> ScopedBinding<S, V> {
    ScopedBinding {
        scope,
        key,
        verb,
        repeatable,
    }
}

pub(super) const fn ubind<V: Copy>(
    key: KeyCode,
    verb: V,
    repeatable: bool,
) -> ScopedBinding<Unscoped, V> {
    ScopedBinding {
        scope: Unscoped,
        key,
        verb,
        repeatable,
    }
}

const fn cbind(
    modifier: ChordMod,
    scope: ChordScope,
    key: KeyCode,
    verb: StudioCommand,
    repeatable: bool,
) -> ScopedBinding<ChordSpec, StudioCommand> {
    ScopedBinding {
        scope: ChordSpec { modifier, scope },
        key,
        verb,
        repeatable,
    }
}

// ============================================================================
// 1. Stationary Left-Hand `WASD`-Zone Workspace Keymap ("Zero Keyboard Workspace Nav")
// ============================================================================

const GLOBAL: NormalSpec = NormalSpec {
    scope: ScopeSet::Global,
    shifted: false,
};
const SHIFT: NormalSpec = NormalSpec {
    shifted: true,
    ..GLOBAL
};

/// The Go menu and direct keys share their ordered lens choices.
pub(crate) fn direct_lenses() -> impl Iterator<Item = (char, DeckKind)> {
    NORMAL_BINDINGS
        .iter()
        .filter_map(|binding| match (binding.key, binding.verb) {
            (KeyCode::Char(key), NormalVerb::Studio(StudioCommand::GoDeck(kind))) => {
                Some((key, kind))
            }
            _ => None,
        })
}

pub(crate) const NORMAL_BINDINGS: &[ScopedBinding<NormalSpec, NormalVerb>] = &[
    sbind(
        GLOBAL,
        ch('`'),
        NormalVerb::Studio(StudioCommand::OpenPalette),
        false,
    ),
    sbind(
        GLOBAL,
        ch('?'),
        NormalVerb::Studio(StudioCommand::HELP),
        false,
    ),
    sbind(GLOBAL, ch('/'), NormalVerb::OpenSearch, false),
    sbind(
        GLOBAL,
        ch('1'),
        NormalVerb::Studio(StudioCommand::GoDeck(DeckKind::Arrange)),
        false,
    ),
    sbind(
        GLOBAL,
        ch('2'),
        NormalVerb::Studio(StudioCommand::GoDeck(DeckKind::Pattern)),
        false,
    ),
    sbind(
        GLOBAL,
        ch('3'),
        NormalVerb::Studio(StudioCommand::GoDeck(DeckKind::Rack)),
        false,
    ),
    sbind(
        GLOBAL,
        ch('4'),
        NormalVerb::Studio(StudioCommand::GoDeck(DeckKind::Mixer)),
        false,
    ),
    sbind(
        GLOBAL,
        ch('5'),
        NormalVerb::Studio(StudioCommand::GoDeck(DeckKind::Sample)),
        false,
    ),
    sbind(GLOBAL, KeyCode::Tab, NormalVerb::CycleFocusNext, true),
    sbind(GLOBAL, KeyCode::BackTab, NormalVerb::CycleFocusPrev, true),
    sbind(GLOBAL, ch('q'), NormalVerb::OpenTargetPie, false),
    sbind(
        GLOBAL,
        ch('g'),
        NormalVerb::OpenLeader(crate::RadialLeader::Go),
        false,
    ),
    sbind(
        GLOBAL,
        ch('t'),
        NormalVerb::OpenLeader(crate::RadialLeader::Transport),
        false,
    ),
    sbind(
        GLOBAL,
        ch('z'),
        NormalVerb::OpenLeader(crate::RadialLeader::Window),
        false,
    ),
    sbind(
        GLOBAL,
        ch('v'),
        NormalVerb::OpenLeader(crate::RadialLeader::Lens),
        false,
    ),
    sbind(
        GLOBAL,
        ch('w'),
        NormalVerb::Target(crate::commands::TargetVerb::MuteOrBypass),
        false,
    ),
    sbind(
        GLOBAL,
        ch('s'),
        NormalVerb::Target(crate::commands::TargetVerb::SoloTarget),
        false,
    ),
    sbind(
        GLOBAL,
        ch('e'),
        NormalVerb::Target(crate::commands::TargetVerb::ExactValueEntry),
        false,
    ),
    sbind(
        GLOBAL,
        ch('='),
        NormalVerb::Target(crate::commands::TargetVerb::ExactValueEntry),
        false,
    ),
    sbind(
        GLOBAL,
        ch('0'),
        NormalVerb::Target(crate::commands::TargetVerb::ResetDefault),
        false,
    ),
    sbind(
        GLOBAL,
        ch('r'),
        NormalVerb::Target(crate::commands::TargetVerb::RenameOrProperties),
        false,
    ),
    sbind(
        GLOBAL,
        ch('m'),
        NormalVerb::Target(crate::commands::TargetVerb::MidiLearn),
        false,
    ),
    sbind(
        GLOBAL,
        ch('a'),
        NormalVerb::Target(crate::commands::TargetVerb::AuditionTarget),
        false,
    ),
    sbind(
        GLOBAL,
        ch('d'),
        NormalVerb::Target(crate::commands::TargetVerb::DuplicateOrDerive),
        false,
    ),
    sbind(
        SHIFT,
        ch('d'),
        NormalVerb::Target(crate::commands::TargetVerb::DeriveTransform),
        false,
    ),
    sbind(GLOBAL, ch('f'), NormalVerb::FitFrameZoom, false),
    sbind(
        GLOBAL,
        ch('x'),
        NormalVerb::Target(crate::commands::TargetVerb::DeleteOrClear),
        false,
    ),
    sbind(
        GLOBAL,
        KeyCode::Delete,
        NormalVerb::Target(crate::commands::TargetVerb::DeleteOrClear),
        false,
    ),
    sbind(GLOBAL, KeyCode::Backspace, NormalVerb::GoBack, false),
    sbind(
        SHIFT,
        ch('x'),
        NormalVerb::Target(crate::commands::TargetVerb::DeleteContainer),
        false,
    ),
    sbind(
        GLOBAL,
        ch('c'),
        NormalVerb::Target(crate::commands::TargetVerb::ComposeOrCreate),
        false,
    ),
    sbind(
        GLOBAL,
        KeyCode::Enter,
        NormalVerb::Target(crate::commands::TargetVerb::ActivateOrOpen),
        false,
    ),
    sbind(
        GLOBAL,
        ch(' '),
        NormalVerb::Studio(StudioCommand::PlayOrStopPreview),
        false,
    ),
    sbind(
        SHIFT,
        ch(' '),
        NormalVerb::Target(crate::commands::TargetVerb::PlayFromTarget),
        false,
    ),
    sbind(
        GLOBAL,
        ch('\\'),
        NormalVerb::Studio(StudioCommand::ToggleLoop),
        false,
    ),
];

pub(crate) fn resolve_normal_binding(
    scope: NormalScope,
    key: KeyEvent,
) -> Option<&'static ScopedBinding<NormalSpec, NormalVerb>> {
    let shifted = key.modifiers.contains(KeyModifiers::SHIFT)
        || matches!(key.code, KeyCode::Char(c) if c.is_ascii_uppercase());
    let code = match key.code {
        KeyCode::Char(c) => ch(c.to_ascii_lowercase()),
        code => code,
    };
    resolve_scoped_binding(NORMAL_BINDINGS, (scope, shifted), code)
}

/// Armed Learn reserves its removal gestures before the ordinary Studio map.
pub(crate) fn unlearns_midi(learning: bool, key: KeyEvent) -> bool {
    learning
        && key.kind != crate::KeyEventKind::Repeat
        && matches!(key.code, KeyCode::Char('x' | 'X') | KeyCode::Backspace)
}

/// Phrase input has first refusal on Studio keys. The continuation petals
/// carry their own bindings so mouse and keyboard use the same musical action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BloomMode {
    Compose,
    Tuplet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BloomAction {
    Petal(usize),
    Duration(u32),
    Dotted,
    BeginTuplet,
    Split(u8),
    CancelTuplet,
    Tie,
    Voicing,
    Triad(cadence_core::music::NeoRiemannianOp),
    Close,
}

const COMPOSE_KEYS: &[(char, BloomAction)] = {
    use crate::phrase_bloom::{
        COMPOSE_DUR_EIGHTH_TICKS, COMPOSE_DUR_HALF_TICKS, COMPOSE_DUR_QUARTER_TICKS,
        COMPOSE_DUR_SIXTEENTH_TICKS,
    };
    use cadence_core::music::NeoRiemannianOp;
    use BloomAction::*;
    &[
        ('1', Duration(COMPOSE_DUR_SIXTEENTH_TICKS)),
        ('2', Duration(COMPOSE_DUR_EIGHTH_TICKS)),
        ('3', Duration(COMPOSE_DUR_QUARTER_TICKS)),
        ('4', Duration(COMPOSE_DUR_HALF_TICKS)),
        ('.', Dotted),
        ('/', BeginTuplet),
        ('=', Tie),
        ('z', Voicing),
        ('Z', Voicing),
        ('P', Triad(NeoRiemannianOp::Parallel)),
        ('L', Triad(NeoRiemannianOp::Leittonwechsel)),
        ('R', Triad(NeoRiemannianOp::Relative)),
        ('c', Close),
        ('C', Close),
    ]
};
const TUPLET_KEYS: &[(char, BloomAction)] = {
    use BloomAction::*;
    &[
        ('2', Split(2)),
        ('3', Split(3)),
        ('4', Split(4)),
        ('5', Split(5)),
        ('/', CancelTuplet),
        ('c', CancelTuplet),
        ('C', CancelTuplet),
    ]
};

impl BloomMode {
    pub(super) fn bindings(self) -> impl Iterator<Item = (char, BloomAction)> {
        let keys = match self {
            Self::Compose => COMPOSE_KEYS,
            Self::Tuplet => TUPLET_KEYS,
        };
        crate::phrase_bloom::COMPOSE_PETAL_SPECS
            .iter()
            .enumerate()
            .take(if self == Self::Compose {
                crate::phrase_bloom::COMPOSE_PETAL_SPECS.len()
            } else {
                0
            })
            .map(|(index, spec)| (spec.key, BloomAction::Petal(index)))
            .chain(keys.iter().copied())
    }

    pub(crate) fn action(self, key: KeyEvent) -> Option<BloomAction> {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        let KeyCode::Char(c) = crate::normalize_shifted_key(key).code else {
            return None;
        };
        self.bindings()
            .find_map(|(ch, action)| (ch == c).then_some(action))
    }
}

// ============================================================================
// 2. Full CUA Standard Shortcuts (`Cmd` on macOS & `Ctrl` Cross-Platform)
// ============================================================================

pub(crate) const CHORD_BINDINGS: &[ScopedBinding<ChordSpec, StudioCommand>] = &[
    cbind(
        ChordMod::Ctrl,
        ChordScope::Overlay,
        ch('c'),
        StudioCommand::DismissOverlay,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Jam,
        ch('c'),
        StudioCommand::LeaveJam,
        false,
    ),
    // Quit (`Cmd/Ctrl+Q`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Any,
        ch('q'),
        StudioCommand::Quit,
        false,
    ),
    // Undo & Redo (`Cmd/Ctrl+Z`, `Cmd/Ctrl+Shift+Z`, `Ctrl+Y`, `Ctrl+R`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('z'),
        StudioCommand::Undo,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceOrSongProperties,
        ch('z'),
        StudioCommand::Redo,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('y'),
        StudioCommand::Redo,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('r'),
        StudioCommand::Redo,
        false,
    ),
    // Clipboard & Selection (`Cmd/Ctrl+X/C/V/A`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('x'),
        StudioCommand::Cut,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('c'),
        StudioCommand::Copy,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('v'),
        StudioCommand::Paste,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('v'),
        StudioCommand::PasteInPlace,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('a'),
        StudioCommand::SelectAllContext,
        false,
    ),
    // Save & Save As (`Cmd/Ctrl+S`, `Cmd/Ctrl+Shift+S`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::Settings,
        ch('s'),
        StudioCommand::SaveConfig,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('s'),
        StudioCommand::SaveActive,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('s'),
        StudioCommand::OpenSaveAs,
        false,
    ),
    // File Hub (`Cmd/Ctrl+F` & `Cmd/Ctrl+O`), Export (`Cmd/Ctrl+Shift+E`), New/Create (`Cmd/Ctrl+N`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('f'),
        StudioCommand::file_tab(crate::FileHubTab::Quick),
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('o'),
        StudioCommand::file_tab(crate::FileHubTab::Quick),
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('e'),
        StudioCommand::file_tab(crate::FileHubTab::Export),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('n'),
        StudioCommand::CreateNode,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('n'),
        StudioCommand::NewProject,
        false,
    ),
    // Settings (`Cmd/Ctrl+,`), Song Properties (`Cmd/Ctrl+I`), Sample Browser (`Cmd/Ctrl+B`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch(','),
        StudioCommand::OpenSettings,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('i'),
        StudioCommand::SONG_PROPERTIES,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('b'),
        StudioCommand::BrowseSamples,
        false,
    ),
    // Command Palette (`Cmd/Ctrl+K`) & Help (`Cmd/Ctrl+/`, `Cmd/Ctrl+?`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceOrJam,
        ch('k'),
        StudioCommand::OpenPalette,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceOrJam,
        ch('p'),
        StudioCommand::OpenPalette,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceJamOrHelp,
        ch('/'),
        StudioCommand::ToggleHelp,
        false,
    ),
    // Live Jam Mode (`Cmd/Ctrl+J`, `Cmd/Ctrl+Shift+J`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceJamOrPreview,
        ch('j'),
        StudioCommand::ToggleJam,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceJamOrPreview,
        ch('j'),
        StudioCommand::ToggleJam,
        false,
    ),
    // View Zoom (`Cmd/Ctrl+=`, `Cmd/Ctrl+-`, `Cmd/Ctrl+0`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('='),
        StudioCommand::ZoomViewIn,
        true,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('+'),
        StudioCommand::ZoomViewIn,
        true,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('-'),
        StudioCommand::ZoomViewOut,
        true,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('0'),
        StudioCommand::ZoomViewReset,
        false,
    ),
];

pub(crate) fn normalize_chord_key(key: KeyEvent) -> (KeyCode, bool) {
    let shifted = key.modifiers.contains(KeyModifiers::SHIFT)
        || matches!(key.code, KeyCode::Char(c) if c.is_ascii_uppercase() || matches!(c, '<' | '?'));
    let norm = match key.code {
        KeyCode::Char('<') => KeyCode::Char(','),
        KeyCode::Char('?') => KeyCode::Char('/'),
        KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
        other => other,
    };
    (norm, shifted)
}

/// Text fields handle clear and commit before the scoped command map.
pub(crate) const CLEAR_TEXT: KeyCode = ch('u');
pub(crate) const COMMIT_ENTRY: KeyCode = KeyCode::Enter;

impl KeyEvent {
    /// Translate the platform command key to the control chord used by Studio.
    /// Leave unassigned system shortcuts such as minimize and hide to the OS.
    pub fn with_command_modifier(mut self) -> Option<Self> {
        let (code, _) = normalize_chord_key(self);
        if !matches!(code, COMMIT_ENTRY | CLEAR_TEXT)
            && !CHORD_BINDINGS.iter().any(|binding| binding.key == code)
        {
            return None;
        }
        self.modifiers |= KeyModifiers::CONTROL;
        Some(self)
    }
}

pub(crate) fn resolve_chord_binding(
    ctx: ChordContext,
    key: KeyEvent,
) -> Option<&'static ScopedBinding<ChordSpec, StudioCommand>> {
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    let (norm, shifted) = normalize_chord_key(key);
    resolve_scoped_binding(CHORD_BINDINGS, (ctx, shifted), norm)
}

// ============================================================================
// 3. Modal Sheet & Dialog Tables (Standard Typing + `↑/↓/←/→/Enter/Esc/Tab`)
// ============================================================================

pub(crate) const HELP_BINDINGS: &[ScopedBinding<Unscoped, HelpVerb>] = &[
    ubind(ch('?'), HelpVerb::Close, false),
    ubind(ch('/'), HelpVerb::StartSearch, false),
    ubind(KeyCode::Left, HelpVerb::PrevTab, true),
    ubind(KeyCode::BackTab, HelpVerb::PrevTab, true),
    ubind(KeyCode::Right, HelpVerb::NextTab, true),
    ubind(KeyCode::Tab, HelpVerb::NextTab, true),
    ubind(ch(' '), HelpVerb::TogglePlay, false),
    ubind(KeyCode::Down, HelpVerb::ScrollDown, true),
    ubind(KeyCode::Up, HelpVerb::ScrollUp, true),
    ubind(dialog::SCROLL_TOP, HelpVerb::ScrollTop, true),
    ubind(dialog::LAST_ROW, HelpVerb::ScrollBottom, true),
    ubind(KeyCode::PageUp, HelpVerb::PageUp, true),
    ubind(KeyCode::PageDown, HelpVerb::PageDown, true),
];

pub(crate) fn resolve_help_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, HelpVerb>> {
    resolve_scoped_binding(HELP_BINDINGS, (), code)
}

pub(crate) const SETTINGS_BINDINGS: &[ScopedBinding<OverlayModeSet, SettingsVerb>] = &[
    sbind(OverlayModeSet::Both, ch('a'), SettingsVerb::AddDir, false),
    sbind(
        OverlayModeSet::Both,
        ch('x'),
        SettingsVerb::RemoveDir,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('f'),
        SettingsVerb::PickFolderDialog,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('F'),
        SettingsVerb::PickFolderDialog,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('r'),
        SettingsVerb::ResetConfig,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('s'),
        SettingsVerb::SaveConfig,
        false,
    ),
];

pub(crate) fn resolve_settings_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static ScopedBinding<OverlayModeSet, SettingsVerb>> {
    resolve_scoped_binding(SETTINGS_BINDINGS, mode, code)
}

pub(crate) const PROPERTY_BINDINGS: &[ScopedBinding<OverlayModeSet, PropertyVerb>] = &[
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        PropertyVerb::Navigate(PropertyMove::NextRow),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        PropertyVerb::Navigate(PropertyMove::PrevRow),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Tab,
        PropertyVerb::Navigate(PropertyMove::NextGroup),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::BackTab,
        PropertyVerb::Navigate(PropertyMove::PrevGroup),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Left,
        PropertyVerb::Adjust(-1),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Right,
        PropertyVerb::Adjust(1),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('c'),
        PropertyVerb::PickCycleBoundary,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Enter,
        PropertyVerb::ActivateRow,
        false,
    ),
    sbind(OverlayModeSet::Both, ch('0'), PropertyVerb::ResetRow, false),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Backspace,
        PropertyVerb::ResetRow,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        dialog::FIRST_ROW,
        PropertyVerb::Navigate(PropertyMove::FirstRow),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        dialog::LAST_ROW,
        PropertyVerb::Navigate(PropertyMove::LastRow),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        dialog::LAST_ROW_ALIAS,
        PropertyVerb::Navigate(PropertyMove::LastRow),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::PageUp,
        PropertyVerb::Navigate(PropertyMove::PageUp),
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::PageDown,
        PropertyVerb::Navigate(PropertyMove::PageDown),
        true,
    ),
];

pub(crate) fn resolve_property_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static ScopedBinding<OverlayModeSet, PropertyVerb>> {
    resolve_scoped_binding(PROPERTY_BINDINGS, mode, code)
}

pub(crate) const CONFIRM_BINDINGS: &[ScopedBinding<Unscoped, ConfirmVerb>] = &[
    ubind(ch('s'), ConfirmVerb::SaveAndContinue, false),
    ubind(ch('y'), ConfirmVerb::Confirm, false),
    ubind(dialog::ACCEPT, ConfirmVerb::AcceptDefault, false),
    ubind(dialog::CANCEL, ConfirmVerb::Cancel, false),
    ubind(ch('n'), ConfirmVerb::Cancel, false),
];

pub(crate) fn resolve_confirm_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, ConfirmVerb>> {
    resolve_scoped_binding(CONFIRM_BINDINGS, (), code)
}

pub(crate) const INSPECT_BINDINGS: &[ScopedBinding<Unscoped, InspectVerb>] = &[
    ubind(ch('r'), InspectVerb::ReloadSamples, false),
    ubind(KeyCode::Down, InspectVerb::ScrollDown, true),
    ubind(KeyCode::Up, InspectVerb::ScrollUp, true),
    ubind(dialog::SCROLL_TOP, InspectVerb::ScrollTop, true),
    ubind(dialog::LAST_ROW, InspectVerb::ScrollBottom, true),
    ubind(KeyCode::PageUp, InspectVerb::PageUp, true),
    ubind(KeyCode::PageDown, InspectVerb::PageDown, true),
];

pub(crate) fn resolve_inspect_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, InspectVerb>> {
    resolve_scoped_binding(INSPECT_BINDINGS, (), code)
}

pub(crate) const FILE_HUB_SAVE_BINDINGS: &[ScopedBinding<Unscoped, FileHubSaveVerb>] = &[
    ubind(KeyCode::Left, FileHubSaveVerb::PrevTab, true),
    ubind(KeyCode::BackTab, FileHubSaveVerb::PrevTab, true),
    ubind(KeyCode::Right, FileHubSaveVerb::NextTab, true),
    ubind(KeyCode::Tab, FileHubSaveVerb::NextTab, true),
    ubind(KeyCode::Down, FileHubSaveVerb::NextRow, true),
    ubind(KeyCode::Up, FileHubSaveVerb::PrevRow, true),
    ubind(ch('e'), FileHubSaveVerb::EditPath, false),
    ubind(KeyCode::Enter, FileHubSaveVerb::RunRow, false),
];

pub(crate) fn resolve_file_hub_save_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, FileHubSaveVerb>> {
    resolve_scoped_binding(FILE_HUB_SAVE_BINDINGS, (), code)
}

pub(crate) const FILE_HUB_EXPORT_BINDINGS: &[ScopedBinding<OverlayModeSet, FileHubExportVerb>] = &[
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        FileHubExportVerb::NextRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        FileHubExportVerb::PrevRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::BackTab,
        FileHubExportVerb::PrevTab,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Tab,
        FileHubExportVerb::NextTab,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Enter,
        FileHubExportVerb::ActivateOrRender,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::Left,
        FileHubExportVerb::PrevTab,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::Right,
        FileHubExportVerb::NextTab,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('e'),
        FileHubExportVerb::EnterEditOrPath,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Left,
        FileHubExportVerb::AdjustOption(-1),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Right,
        FileHubExportVerb::AdjustOption(1),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('+'),
        FileHubExportVerb::AdjustCustomBars(FileHubExportVerb::CUSTOM_BAR_STEP),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('='),
        FileHubExportVerb::AdjustCustomBars(FileHubExportVerb::CUSTOM_BAR_STEP),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('-'),
        FileHubExportVerb::AdjustCustomBars(-FileHubExportVerb::CUSTOM_BAR_STEP),
        true,
    ),
];

pub(crate) fn resolve_file_hub_export_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static ScopedBinding<OverlayModeSet, FileHubExportVerb>> {
    resolve_scoped_binding(FILE_HUB_EXPORT_BINDINGS, mode, code)
}
