//! Declarative command intents, generic scoped binding engine, and unified `COMMANDS` catalog.
//!
//! Single point of truth for modeless Bimanual Left-Hand Cluster + Mouse dispatch, Full CUA
//! shortcuts, key-repeat gating, follow-suspension semantics, `?` Help entries, and Action Palette.

mod bindings;
mod catalog;

pub(crate) use bindings::{
    normalize_chord_key, resolve_chord_binding, resolve_confirm_binding,
    resolve_file_hub_export_binding, resolve_file_hub_save_binding, resolve_help_binding,
    resolve_inspect_binding, resolve_normal_binding, resolve_settings_binding,
    resolve_song_props_binding, resolve_tutorial_binding,
};
#[cfg(test)]
pub(crate) use bindings::{
    CHORD_BINDINGS, CONFIRM_BINDINGS, FILE_HUB_EXPORT_BINDINGS, FILE_HUB_SAVE_BINDINGS,
    HELP_BINDINGS, INSPECT_BINDINGS, NORMAL_BINDINGS, SETTINGS_BINDINGS, SONG_PROPS_BINDINGS,
    TUTORIAL_BINDINGS,
};
pub use catalog::HELP_ENTRIES;
pub(crate) use catalog::{StaticPaletteOp, COMMANDS};

use crate::{App, KeyCode, KeyEvent, KeyModifiers, Workspace};

// ============================================================================
// Generic Scoped Binding Engine
// ============================================================================

/// Scope predicate with specificity precedence (`higher u8` wins on overlap).
pub(crate) trait BindingScope: Copy {
    type Context: Copy;
    fn matches(self, ctx: Self::Context) -> bool;
    fn specificity(self) -> u8;
}

/// Unscoped marker for single-context modal sheets (`Help`, `Confirm`, `Inspect`, `Tutorial`, `FileHubSave`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Unscoped;

impl BindingScope for Unscoped {
    type Context = ();
    #[inline]
    fn matches(self, (): ()) -> bool {
        true
    }
    #[inline]
    fn specificity(self) -> u8 {
        1
    }
}

/// Generic declarative keybinding shared across workspace decks, CUA chords, and modal overlays.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScopedBinding<S, V> {
    pub scope: S,
    pub key: KeyCode,
    pub verb: V,
    pub repeatable: bool,
}

/// Resolve the single highest-specificity matching binding in `table` for `(ctx, code)`.
pub(crate) fn resolve_scoped_binding<S: BindingScope, V: Copy>(
    table: &'static [ScopedBinding<S, V>],
    ctx: S::Context,
    code: KeyCode,
) -> Option<&'static ScopedBinding<S, V>> {
    let mut best: Option<&'static ScopedBinding<S, V>> = None;
    for binding in table {
        if binding.key == code
            && binding.scope.matches(ctx)
            && best.is_none_or(|prev| binding.scope.specificity() > prev.scope.specificity())
        {
            best = Some(binding);
        }
    }
    best
}

// ============================================================================
// Workspace Deck Scopes
// ============================================================================

/// Focused deck context in the modeless studio workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NormalScope {
    ArrangePlacements,
    ArrangeEvaluated,
    PatternNotes,
    PatternValues,
    PatternRhythm,
    PatternDerived,
    PatternGenerator,
    Mixer,
    BankLaunch,
    BankMaterial,
    Take,
    GraphSignal,
    GraphComposition,
    Sample,
    Macros,
    DevicesAudio,
    DevicesMidi,
    DetailPlacement,
    DetailSection,
    DetailLane,
    DetailChannel,
    DetailEffect,
    DetailFilterEffect,
    DetailInstrumentPanel,
    DetailInstrumentPatchbay,
    DetailInstrumentZones,
    Global,
}

impl NormalScope {
    #[cfg(test)]
    pub(crate) const ALL: &'static [NormalScope] = &[
        Self::ArrangePlacements,
        Self::ArrangeEvaluated,
        Self::PatternNotes,
        Self::PatternValues,
        Self::PatternRhythm,
        Self::PatternDerived,
        Self::PatternGenerator,
        Self::Mixer,
        Self::BankLaunch,
        Self::BankMaterial,
        Self::Take,
        Self::GraphSignal,
        Self::GraphComposition,
        Self::Sample,
        Self::Macros,
        Self::DevicesAudio,
        Self::DevicesMidi,
        Self::DetailPlacement,
        Self::DetailSection,
        Self::DetailLane,
        Self::DetailChannel,
        Self::DetailEffect,
        Self::DetailFilterEffect,
        Self::DetailInstrumentPanel,
        Self::DetailInstrumentPatchbay,
        Self::DetailInstrumentZones,
        Self::Global,
    ];
}

/// Set of [`NormalScope`]s a binding applies to, ordered by specificity:
/// [`ScopeSet::Exact`] (`3`) > group sets (`2`) > [`ScopeSet::Global`] (`1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeSet {
    Global,
    Exact(NormalScope),
    PatternAll,
    ObjectDeck,
}

impl ScopeSet {
    pub(crate) const fn specificity_const(self) -> u8 {
        match self {
            Self::Exact(_) => 3,
            Self::Global => 1,
            Self::PatternAll | Self::ObjectDeck => 2,
        }
    }

    pub(crate) const fn matches(self, scope: NormalScope) -> bool {
        match self {
            Self::Global => true,
            Self::Exact(target) => scope as u8 == target as u8,
            Self::PatternAll => matches!(
                scope,
                NormalScope::PatternNotes
                    | NormalScope::PatternValues
                    | NormalScope::PatternRhythm
                    | NormalScope::PatternDerived
                    | NormalScope::PatternGenerator
            ),
            Self::ObjectDeck => matches!(
                scope,
                NormalScope::DetailPlacement
                    | NormalScope::DetailSection
                    | NormalScope::DetailLane
                    | NormalScope::DetailChannel
                    | NormalScope::DetailEffect
                    | NormalScope::DetailFilterEffect
                    | NormalScope::DetailInstrumentPanel
                    | NormalScope::DetailInstrumentPatchbay
                    | NormalScope::DetailInstrumentZones
            ),
        }
    }
}

impl BindingScope for ScopeSet {
    type Context = NormalScope;
    #[inline]
    fn matches(self, ctx: NormalScope) -> bool {
        Self::matches(self, ctx)
    }
    #[inline]
    fn specificity(self) -> u8 {
        self.specificity_const()
    }
}

// ============================================================================
// Global CUA Chord & Modal Sub-Mode Scopes
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChordMod {
    Ctrl,
    CtrlShift,
    CtrlAny,
}

impl ChordMod {
    pub(crate) const fn matches(self, shifted: bool) -> bool {
        match self {
            Self::Ctrl => !shifted,
            Self::CtrlShift => shifted,
            Self::CtrlAny => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChordContext {
    Workspace,
    Insert,
    Jam,
    Help,
    Settings,
    PreviewBrowser,
    SongProperties,
    Other,
}

impl ChordContext {
    #[cfg(test)]
    pub(crate) const ALL: &'static [ChordContext] = &[
        Self::Workspace,
        Self::Insert,
        Self::Jam,
        Self::Help,
        Self::Settings,
        Self::PreviewBrowser,
        Self::SongProperties,
        Self::Other,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChordScope {
    Any,
    Workspace,
    WorkspaceOrInsert,
    WorkspaceOrJam,
    WorkspaceJamOrHelp,
    WorkspaceJamOrPreview,
    WorkspaceOrSongProperties,
    Settings,
}

impl ChordScope {
    pub(crate) const fn matches(self, ctx: ChordContext) -> bool {
        match self {
            Self::Any => true,
            Self::Workspace => matches!(ctx, ChordContext::Workspace),
            Self::WorkspaceOrInsert => {
                matches!(ctx, ChordContext::Workspace | ChordContext::Insert)
            }
            Self::WorkspaceOrJam => matches!(ctx, ChordContext::Workspace | ChordContext::Jam),
            Self::WorkspaceJamOrHelp => matches!(
                ctx,
                ChordContext::Workspace | ChordContext::Jam | ChordContext::Help
            ),
            Self::WorkspaceJamOrPreview => matches!(
                ctx,
                ChordContext::Workspace | ChordContext::Jam | ChordContext::PreviewBrowser
            ),
            Self::WorkspaceOrSongProperties => {
                matches!(ctx, ChordContext::Workspace | ChordContext::SongProperties)
            }
            Self::Settings => matches!(ctx, ChordContext::Settings),
        }
    }
}

/// Combined modifier + context scope for `Cmd` / `Ctrl` / `Cmd+Shift` / `Ctrl+Shift` chords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChordSpec {
    pub modifier: ChordMod,
    pub scope: ChordScope,
}

impl BindingScope for ChordSpec {
    type Context = (ChordContext, bool);
    #[inline]
    fn matches(self, (ctx, shifted): (ChordContext, bool)) -> bool {
        self.modifier.matches(shifted) && self.scope.matches(ctx)
    }
    #[inline]
    fn specificity(self) -> u8 {
        match self.scope {
            ChordScope::Settings => 3,
            ChordScope::Any => 1,
            _ => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum OverlaySubMode {
    Browse,
    Edit,
}

impl OverlaySubMode {
    #[cfg(test)]
    pub(crate) const ALL: &'static [OverlaySubMode] = &[Self::Browse, Self::Edit];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayModeSet {
    Both,
    Exact(OverlaySubMode),
}

impl OverlayModeSet {
    pub(crate) const fn matches(self, mode: OverlaySubMode) -> bool {
        match self {
            Self::Both => true,
            Self::Exact(target) => mode as u8 == target as u8,
        }
    }
}

impl BindingScope for OverlayModeSet {
    type Context = OverlaySubMode;
    #[inline]
    fn matches(self, ctx: OverlaySubMode) -> bool {
        Self::matches(self, ctx)
    }
    #[inline]
    fn specificity(self) -> u8 {
        match self {
            Self::Exact(_) => 2,
            Self::Both => 1,
        }
    }
}

// ============================================================================
// Stationary Left-Hand `WASD`-Zone Verbs, Full CUA Chords & Modal Sheet Verbs
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NormalVerb {
    // ── Command Palette, Help & Filter ──
    OpenPalette,
    OpenHelp,
    OpenSearch,

    // ── Direct Deck Row (`1..5`) & Pane Cycle (`Tab` / `Shift+Tab`) ──
    FocusArrange,
    FocusPattern,
    FocusInstrument,
    FocusMixer,
    FocusSampleOrBank,
    CycleFocusNext,
    CycleFocusPrev,

    // ── Cursor Pie Radials (`Q`, `G`, `T`, `Z`, `V`) ──
    OpenTargetPie,
    OpenGoPie,
    OpenTransportPie,
    OpenLayoutPie,
    OpenLensPie,

    // ── Hover-First Left-Hand Studio Verbs (`WASD` Cluster + `0` / `=`) ──
    MuteOrBypass,
    SoloTarget,
    ExactValueEntry,
    ResetDefault,
    RenameOrProperties,
    AuditionTarget,
    DuplicateOrDerive,
    DeriveTransform,
    FitFrameZoom,
    DeleteOrClear,
    DeleteContainer,
    ComposeOrCreate,
    ActivateOrOpen,
    GoBack,

    // ── Transport & Step Insert ──
    TogglePlay,
    PlayFromTarget,
    ToggleSongLoop,
    EnterStepInsert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChordVerb {
    Quit,
    ToggleJam,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenPalette,
    ToggleHelp,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PasteInPlace,
    SelectAllContext,
    OpenFileHubQuick,
    OpenSaveAs,
    OpenExport,
    OpenSongProperties,
    OpenSettings,
    BrowseSamples,
    BeginCreate,
    NewProject,
    SaveConfig,
    SaveActive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HelpVerb {
    Close,
    StartSearch,
    PrevTab,
    NextTab,
    TogglePlay,
    ScrollDown,
    ScrollUp,
    ScrollTop,
    ScrollBottom,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SettingsVerb {
    NextRow,
    PrevRow,
    FirstRow,
    LastRow,
    PageUp,
    PageDown,
    NextGroup,
    PrevGroup,
    PickCycleBoundary,
    AddDir,
    RemoveDir,
    PickFolderDialog,
    ResetConfig,
    SaveConfig,
    ActivateRow,
    Adjust { direction: i8, coarse: bool },
    ResetRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SongPropsVerb {
    NextRow,
    PrevRow,
    FirstRow,
    LastRow,
    PageUp,
    PageDown,
    NextGroup,
    PrevGroup,
    PickCycleBoundary,
    ActivateRow,
    Adjust { direction: i8, coarse: bool },
    ResetRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ConfirmVerb {
    SaveAndQuit,
    Confirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum InspectVerb {
    ReloadSamples,
    ScrollDown,
    ScrollUp,
    ScrollTop,
    ScrollBottom,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TutorialVerb {
    NextLesson,
    PrevLesson,
    TryCommand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FileHubSaveVerb {
    PrevTab,
    NextTab,
    NextRow,
    PrevRow,
    EditPath,
    RunRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FileHubExportVerb {
    NextRow,
    PrevRow,
    PrevTab,
    NextTab,
    EnterEditOrPath,
    AdjustOption(isize),
    AdjustCustomBars(i32),
    ActivateOrRender,
}

/// Unified typed command intent resolved from a key event or CUA chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CommandIntent {
    Normal(NormalVerb),
    Chord(ChordVerb),
}

/// How an intent interacts with viewport `FollowMode` on timeline/pattern canvases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FollowEffect {
    Keep,
    Suspend,
    #[allow(dead_code)]
    SeedAndSuspend,
}

impl CommandIntent {
    /// Authoritative Follow-suspension policy derived directly from the resolved [`CommandIntent`].
    pub(crate) fn follow_effect(
        self,
        ws: Workspace,
        _evaluated_arrange: bool,
        _value_canvas: bool,
    ) -> FollowEffect {
        if ws == Workspace::Mixer {
            return FollowEffect::Keep;
        }
        match self {
            Self::Chord(ChordVerb::Cut | ChordVerb::Paste) => FollowEffect::Suspend,
            Self::Chord(_) => FollowEffect::Keep,
            Self::Normal(v) => match v {
                NormalVerb::DeleteOrClear
                | NormalVerb::DuplicateOrDerive
                | NormalVerb::DeriveTransform
                | NormalVerb::EnterStepInsert
                    if ws == Workspace::Pattern =>
                {
                    FollowEffect::Suspend
                }
                _ => FollowEffect::Keep,
            },
        }
    }
}

impl App {
    /// Resolve the active workspace [`CommandIntent`] for `key` without mutating state.
    pub(crate) fn resolve_workspace_intent(&self, key: KeyEvent) -> Option<CommandIntent> {
        if key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            let ctx = self.chord_context();
            return resolve_chord_binding(ctx, key).map(|b| CommandIntent::Chord(b.verb));
        }
        if key.modifiers.contains(KeyModifiers::SHIFT) && key.code == KeyCode::Char(' ') {
            return Some(CommandIntent::Normal(NormalVerb::PlayFromTarget));
        }
        let scope = self.normal_scope();
        resolve_normal_binding(scope, key.code).map(|b| CommandIntent::Normal(b.verb))
    }
}
