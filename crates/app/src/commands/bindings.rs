//! Declarative scoped keybinding tables for the Modeless Bimanual Left-Hand Cluster,
//! Full CUA shortcuts (`Cmd` on macOS & `Ctrl` cross-platform), and Modal Sheets.

use super::{
    resolve_scoped_binding, ChordContext, ChordMod, ChordScope, ChordSpec, ChordVerb, ConfirmVerb,
    FileHubExportVerb, FileHubSaveVerb, HelpVerb, InspectVerb, NormalScope, NormalVerb,
    OverlayModeSet, OverlaySubMode, ScopeSet, ScopedBinding, SettingsVerb, SongPropsVerb,
    TutorialVerb, Unscoped,
};
use crate::{KeyCode, KeyEvent, KeyModifiers};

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

const fn ubind<V: Copy>(key: KeyCode, verb: V, repeatable: bool) -> ScopedBinding<Unscoped, V> {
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
    verb: ChordVerb,
    repeatable: bool,
) -> ScopedBinding<ChordSpec, ChordVerb> {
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

pub(crate) const NORMAL_BINDINGS: &[ScopedBinding<ScopeSet, NormalVerb>] = &[
    // Command Palette, Help & Filter
    sbind(ScopeSet::Global, ch('`'), NormalVerb::OpenPalette, false),
    sbind(ScopeSet::Global, ch('?'), NormalVerb::OpenHelp, false),
    sbind(ScopeSet::Global, ch('/'), NormalVerb::OpenSearch, false),
    // Direct Top-Row Deck Focus (`1..5`) & Pane Cycling (`Tab` / `Shift+Tab`)
    sbind(ScopeSet::Global, ch('1'), NormalVerb::FocusArrange, false),
    sbind(ScopeSet::Global, ch('2'), NormalVerb::FocusPattern, false),
    sbind(
        ScopeSet::Global,
        ch('3'),
        NormalVerb::FocusInstrument,
        false,
    ),
    sbind(ScopeSet::Global, ch('4'), NormalVerb::FocusMixer, false),
    sbind(
        ScopeSet::Global,
        ch('5'),
        NormalVerb::FocusSampleOrBank,
        false,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::Tab,
        NormalVerb::CycleFocusNext,
        true,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::BackTab,
        NormalVerb::CycleFocusPrev,
        true,
    ),
    // Left-Hand Cursor Pie Radials (`Q`, `G`, `T`, `Z`, `V`)
    sbind(ScopeSet::Global, ch('q'), NormalVerb::OpenTargetPie, false),
    sbind(ScopeSet::Global, ch('Q'), NormalVerb::OpenTargetPie, false),
    sbind(ScopeSet::Global, ch('g'), NormalVerb::OpenGoPie, false),
    sbind(ScopeSet::Global, ch('G'), NormalVerb::OpenGoPie, false),
    sbind(
        ScopeSet::Global,
        ch('t'),
        NormalVerb::OpenTransportPie,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('T'),
        NormalVerb::OpenTransportPie,
        false,
    ),
    sbind(ScopeSet::Global, ch('z'), NormalVerb::OpenLayoutPie, false),
    sbind(ScopeSet::Global, ch('Z'), NormalVerb::OpenLayoutPie, false),
    sbind(ScopeSet::Global, ch('v'), NormalVerb::OpenLensPie, false),
    sbind(ScopeSet::Global, ch('V'), NormalVerb::OpenLensPie, false),
    // Hover-First Left-Hand Studio Verbs
    sbind(ScopeSet::Global, ch('w'), NormalVerb::MuteOrBypass, false),
    sbind(ScopeSet::Global, ch('W'), NormalVerb::MuteOrBypass, false),
    sbind(ScopeSet::Global, ch('s'), NormalVerb::SoloTarget, false),
    sbind(ScopeSet::Global, ch('S'), NormalVerb::SoloTarget, false),
    sbind(
        ScopeSet::Global,
        ch('e'),
        NormalVerb::ExactValueEntry,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('E'),
        NormalVerb::ExactValueEntry,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('='),
        NormalVerb::ExactValueEntry,
        false,
    ),
    sbind(ScopeSet::Global, ch('0'), NormalVerb::ResetDefault, false),
    sbind(
        ScopeSet::Global,
        ch('r'),
        NormalVerb::RenameOrProperties,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('R'),
        NormalVerb::RenameOrProperties,
        false,
    ),
    sbind(ScopeSet::Global, ch('a'), NormalVerb::AuditionTarget, false),
    sbind(ScopeSet::Global, ch('A'), NormalVerb::AuditionTarget, false),
    sbind(
        ScopeSet::Global,
        ch('d'),
        NormalVerb::DuplicateOrDerive,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('D'),
        NormalVerb::DeriveTransform,
        false,
    ),
    sbind(ScopeSet::Global, ch('f'), NormalVerb::FitFrameZoom, false),
    sbind(ScopeSet::Global, ch('F'), NormalVerb::FitFrameZoom, false),
    sbind(ScopeSet::Global, ch('x'), NormalVerb::DeleteOrClear, false),
    sbind(
        ScopeSet::Global,
        KeyCode::Delete,
        NormalVerb::DeleteOrClear,
        false,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::Backspace,
        NormalVerb::GoBack,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('X'),
        NormalVerb::DeleteContainer,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('c'),
        NormalVerb::ComposeOrCreate,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('C'),
        NormalVerb::ComposeOrCreate,
        false,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::Enter,
        NormalVerb::ActivateOrOpen,
        false,
    ),
    // Transport & Optional Piano-Keyboard Step Insert
    sbind(ScopeSet::Global, ch(' '), NormalVerb::TogglePlay, false),
    sbind(
        ScopeSet::Global,
        ch('\\'),
        NormalVerb::ToggleSongLoop,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('i'),
        NormalVerb::EnterStepInsert,
        false,
    ),
];

pub(crate) fn resolve_normal_binding(
    scope: NormalScope,
    code: KeyCode,
) -> Option<&'static ScopedBinding<ScopeSet, NormalVerb>> {
    resolve_scoped_binding(NORMAL_BINDINGS, scope, code)
}

// ============================================================================
// 2. Full CUA Standard Shortcuts (`Cmd` on macOS & `Ctrl` Cross-Platform)
// ============================================================================

pub(crate) const CHORD_BINDINGS: &[ScopedBinding<ChordSpec, ChordVerb>] = &[
    // Quit (`Cmd/Ctrl+Q`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Any,
        ch('q'),
        ChordVerb::Quit,
        false,
    ),
    // Undo & Redo (`Cmd/Ctrl+Z`, `Cmd/Ctrl+Shift+Z`, `Ctrl+Y`, `Ctrl+R`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('z'),
        ChordVerb::Undo,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceOrSongProperties,
        ch('z'),
        ChordVerb::Redo,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('y'),
        ChordVerb::Redo,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('r'),
        ChordVerb::Redo,
        false,
    ),
    // Clipboard & Selection (`Cmd/Ctrl+X/C/V/A`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('x'),
        ChordVerb::Cut,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('c'),
        ChordVerb::Copy,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('v'),
        ChordVerb::Paste,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('v'),
        ChordVerb::PasteInPlace,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('a'),
        ChordVerb::SelectAllContext,
        false,
    ),
    // Save & Save As (`Cmd/Ctrl+S`, `Cmd/Ctrl+Shift+S`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::Settings,
        ch('s'),
        ChordVerb::SaveConfig,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('s'),
        ChordVerb::SaveActive,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('s'),
        ChordVerb::OpenSaveAs,
        false,
    ),
    // File Hub (`Cmd/Ctrl+F` & `Cmd/Ctrl+O`), Export (`Cmd/Ctrl+Shift+E`), New/Create (`Cmd/Ctrl+N`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('f'),
        ChordVerb::OpenFileHubQuick,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('o'),
        ChordVerb::OpenFileHubQuick,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('e'),
        ChordVerb::OpenExport,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('n'),
        ChordVerb::BeginCreate,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('n'),
        ChordVerb::NewProject,
        false,
    ),
    // Settings (`Cmd/Ctrl+,`), Song Properties (`Cmd/Ctrl+I`), Sample Browser (`Cmd/Ctrl+B`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch(','),
        ChordVerb::OpenSettings,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('i'),
        ChordVerb::OpenSongProperties,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch('b'),
        ChordVerb::BrowseSamples,
        false,
    ),
    // Command Palette (`Cmd/Ctrl+K`) & Help (`Cmd/Ctrl+/`, `Cmd/Ctrl+?`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceOrJam,
        ch('k'),
        ChordVerb::OpenPalette,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceOrJam,
        ch('p'),
        ChordVerb::OpenPalette,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceJamOrHelp,
        ch('/'),
        ChordVerb::ToggleHelp,
        false,
    ),
    // Live Jam Mode (`Cmd/Ctrl+J`, `Cmd/Ctrl+Shift+J`)
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceJamOrPreview,
        ch('j'),
        ChordVerb::ToggleJam,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceJamOrPreview,
        ch('j'),
        ChordVerb::ToggleJam,
        false,
    ),
    // View Zoom (`Cmd/Ctrl+=`, `Cmd/Ctrl+-`, `Cmd/Ctrl+0`)
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceOrInsert,
        ch('='),
        ChordVerb::ZoomIn,
        true,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceOrInsert,
        ch('+'),
        ChordVerb::ZoomIn,
        true,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceOrInsert,
        ch('-'),
        ChordVerb::ZoomOut,
        true,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::WorkspaceOrInsert,
        ch('0'),
        ChordVerb::ZoomReset,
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

pub(crate) fn resolve_chord_binding(
    ctx: ChordContext,
    key: KeyEvent,
) -> Option<&'static ScopedBinding<ChordSpec, ChordVerb>> {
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
    ubind(ch('0'), HelpVerb::ScrollTop, true),
    ubind(KeyCode::Home, HelpVerb::ScrollTop, true),
    ubind(KeyCode::End, HelpVerb::ScrollBottom, true),
    ubind(KeyCode::PageUp, HelpVerb::PageUp, true),
    ubind(KeyCode::PageDown, HelpVerb::PageDown, true),
];

pub(crate) fn resolve_help_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, HelpVerb>> {
    resolve_scoped_binding(HELP_BINDINGS, (), code)
}

pub(crate) const SETTINGS_BINDINGS: &[ScopedBinding<OverlayModeSet, SettingsVerb>] = &[
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        SettingsVerb::NextRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        SettingsVerb::PrevRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Tab,
        SettingsVerb::NextGroup,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::BackTab,
        SettingsVerb::PrevGroup,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Left,
        SettingsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Right,
        SettingsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('c'),
        SettingsVerb::PickCycleBoundary,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Enter,
        SettingsVerb::ActivateRow,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Home,
        SettingsVerb::FirstRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::End,
        SettingsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::PageUp,
        SettingsVerb::PageUp,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::PageDown,
        SettingsVerb::PageDown,
        true,
    ),
    sbind(OverlayModeSet::Both, ch('a'), SettingsVerb::AddDir, false),
    sbind(
        OverlayModeSet::Both,
        ch('x'),
        SettingsVerb::RemoveDir,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Backspace,
        SettingsVerb::ResetRow,
        false,
    ),
    sbind(OverlayModeSet::Both, ch('0'), SettingsVerb::ResetRow, false),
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

pub(crate) const SONG_PROPS_BINDINGS: &[ScopedBinding<OverlayModeSet, SongPropsVerb>] = &[
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        SongPropsVerb::NextRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        SongPropsVerb::PrevRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Tab,
        SongPropsVerb::NextGroup,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::BackTab,
        SongPropsVerb::PrevGroup,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Left,
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Right,
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('c'),
        SongPropsVerb::PickCycleBoundary,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Enter,
        SongPropsVerb::ActivateRow,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('0'),
        SongPropsVerb::ResetRow,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Backspace,
        SongPropsVerb::ResetRow,
        false,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Home,
        SongPropsVerb::FirstRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::End,
        SongPropsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::PageUp,
        SongPropsVerb::PageUp,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::PageDown,
        SongPropsVerb::PageDown,
        true,
    ),
];

pub(crate) fn resolve_song_props_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static ScopedBinding<OverlayModeSet, SongPropsVerb>> {
    resolve_scoped_binding(SONG_PROPS_BINDINGS, mode, code)
}

pub(crate) const CONFIRM_BINDINGS: &[ScopedBinding<Unscoped, ConfirmVerb>] = &[
    ubind(ch('s'), ConfirmVerb::SaveAndQuit, false),
    ubind(ch('y'), ConfirmVerb::Confirm, false),
    ubind(KeyCode::Enter, ConfirmVerb::Confirm, false),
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
    ubind(ch('0'), InspectVerb::ScrollTop, true),
    ubind(KeyCode::Home, InspectVerb::ScrollTop, true),
    ubind(KeyCode::End, InspectVerb::ScrollBottom, true),
    ubind(KeyCode::PageUp, InspectVerb::PageUp, true),
    ubind(KeyCode::PageDown, InspectVerb::PageDown, true),
];

pub(crate) fn resolve_inspect_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, InspectVerb>> {
    resolve_scoped_binding(INSPECT_BINDINGS, (), code)
}

pub(crate) const TUTORIAL_BINDINGS: &[ScopedBinding<Unscoped, TutorialVerb>] = &[
    ubind(KeyCode::Down, TutorialVerb::NextLesson, true),
    ubind(KeyCode::Right, TutorialVerb::NextLesson, true),
    ubind(KeyCode::Up, TutorialVerb::PrevLesson, true),
    ubind(KeyCode::Left, TutorialVerb::PrevLesson, true),
    ubind(KeyCode::Enter, TutorialVerb::TryCommand, false),
];

pub(crate) fn resolve_tutorial_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, TutorialVerb>> {
    resolve_scoped_binding(TUTORIAL_BINDINGS, (), code)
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
        FileHubExportVerb::AdjustCustomBars(4),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('='),
        FileHubExportVerb::AdjustCustomBars(4),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('-'),
        FileHubExportVerb::AdjustCustomBars(-4),
        true,
    ),
];

pub(crate) fn resolve_file_hub_export_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static ScopedBinding<OverlayModeSet, FileHubExportVerb>> {
    resolve_scoped_binding(FILE_HUB_EXPORT_BINDINGS, mode, code)
}
