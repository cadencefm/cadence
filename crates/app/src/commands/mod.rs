//! Declarative command intents, generic scoped binding engine, and command catalog.
//!
//! Single point of truth for modeless Bimanual Left-Hand Cluster + Mouse dispatch, Full CUA
//! shortcuts, key-repeat gating, follow-suspension semantics, `?` Help entries, and Action Palette.

mod available;
mod bindings;
pub(crate) mod browser;
mod catalog;
mod inserts;
pub(crate) mod palette;
pub(crate) use inserts::Insert;
pub(crate) mod dialog;
mod help;
pub(crate) mod performance;
mod shortcuts;
pub(crate) use bindings::{direct_lenses, BloomAction, BloomMode};
pub(crate) use shortcuts::{clear_text_hint, commit_entry_hint, ShortcutHint, ShortcutIndex};

pub(crate) use bindings::{
    normalize_chord_key, resolve_chord_binding, resolve_confirm_binding,
    resolve_file_hub_export_binding, resolve_file_hub_save_binding, resolve_help_binding,
    resolve_inspect_binding, resolve_normal_binding, resolve_property_binding,
    resolve_settings_binding, unlearns_midi, CLEAR_TEXT, COMMIT_ENTRY,
};
#[cfg(test)]
pub(crate) use bindings::{
    CHORD_BINDINGS, CONFIRM_BINDINGS, FILE_HUB_EXPORT_BINDINGS, FILE_HUB_SAVE_BINDINGS,
    HELP_BINDINGS, INSPECT_BINDINGS, NORMAL_BINDINGS, PROPERTY_BINDINGS, SETTINGS_BINDINGS,
};
pub use catalog::{Replacement, StudioCommand};

use crate::{KeyCode, Workspace};
mod hints;
pub(crate) use hints::confirm_button_shortcut;

/// Read-only keyboard, menu and palette projection for one session observation.
pub struct CommandView<'a> {
    editor: &'a crate::Editor,
    playback: &'a crate::Playback,
    parameters: crate::param_ops::Parameters<'a>,
    config: &'a cadence_core::config::UserConfig,
    assets: &'a crate::AssetCatalogs,
    capture: &'a crate::CaptureSession,
    bindings: crate::Bindings,
}

impl<'a> CommandView<'a> {
    pub(crate) fn new(
        editor: &'a crate::Editor,
        playback: &'a crate::Playback,
        hardware: &'a crate::Hardware,
        assets: &'a crate::AssetCatalogs,
    ) -> Self {
        let capture = hardware.capture();
        let parameters = crate::param_ops::Parameters::for_edit(
            playback,
            assets,
            editor.workspace().arrange().step,
        );
        Self {
            editor,
            playback,
            parameters,
            assets,
            capture,
            config: hardware.config(),
            bindings: editor.bindings(playback.document().project(), capture),
        }
    }

    pub fn menu(&self) -> crate::radial::Menu<'a> {
        crate::radial::Menu::new(self.playback, self.editor, self.parameters, self.capture)
    }

    pub(crate) fn palette(&self) -> palette::PaletteState {
        palette::PaletteState::new(available::Catalog::entries(self))
    }

    fn controls(&self) -> crate::Controls<'a> {
        crate::Controls::new(
            self.editor.workspace(),
            self.parameters,
            self.playback.document().flags(),
        )
    }

    fn at_cursor(&self) -> Option<crate::Block> {
        let w = self.editor.workspace();
        w.arrange().block(
            self.playback.document().project(),
            w.selection().placement()?,
        )
    }
}

/// Musical transport intents shared by the palette and the marking menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransportCommand {
    ToggleFollow,
    CueBar,
    LoopSection,
    ClearLoop,
    CancelAllPending,
    CycleLaunchBoundary,
    OpenCyclePicker,
    ToggleEditTiming,
    CycleEndRule,
    Stop,
    ToggleTakeArmed,
    SetTakeArmed(bool),
    RestartLoop,
    ToggleAudioRecord,
    OpenRecordDialog,
    CycleInputMonitor,
    CueCursor { play: bool },
    ClearMeters,
    OpenBounceDialog,
}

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
    Bank,
    Take,
    GraphSignal,
    GraphComposition,
    Sample,
    Macros,
    DevicesAudio,
    DevicesMidi,
    DetailRackBus,
    DetailEffect,
    DetailFilterEffect,
    DetailRackPanel,
    DetailRackPatchbay,
    DetailRackZones,
    Orbit,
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
        Self::Bank,
        Self::Take,
        Self::GraphSignal,
        Self::GraphComposition,
        Self::Sample,
        Self::Macros,
        Self::DevicesAudio,
        Self::DevicesMidi,
        Self::DetailRackBus,
        Self::DetailEffect,
        Self::DetailFilterEffect,
        Self::DetailRackPanel,
        Self::DetailRackPatchbay,
        Self::DetailRackZones,
        Self::Orbit,
        Self::Global,
    ];
}

/// Set of [`NormalScope`]s a binding applies to, ordered by specificity:
/// group sets (`2`) > [`ScopeSet::Global`] (`1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeSet {
    Global,
    PatternAll,
    ObjectDeck,
}

impl ScopeSet {
    pub(crate) const fn matches(self, scope: NormalScope) -> bool {
        match self {
            Self::Global => true,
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
                NormalScope::DetailRackBus
                    | NormalScope::DetailEffect
                    | NormalScope::DetailFilterEffect
                    | NormalScope::DetailRackPanel
                    | NormalScope::DetailRackPatchbay
                    | NormalScope::DetailRackZones
            ),
        }
    }
}

/// A shifted assignment takes precedence over the same key's ordinary action.
/// Shift without a separate binding keeps the action (e.g. Shift+Enter).
#[derive(Clone, Copy, Debug)]
pub(crate) struct NormalSpec {
    scope: ScopeSet,
    shifted: bool,
}

impl BindingScope for NormalSpec {
    type Context = (NormalScope, bool);

    fn matches(self, (scope, shifted): Self::Context) -> bool {
        self.scope.matches(scope) && (!self.shifted || shifted)
    }

    fn specificity(self) -> u8 {
        let scope = match self.scope {
            ScopeSet::Global => 1,
            ScopeSet::PatternAll | ScopeSet::ObjectDeck => 2,
        };
        scope + u8::from(self.shifted) * 2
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
    Overlay,
    Jam,
    Workspace,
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
            Self::Overlay => !matches!(ctx, ChordContext::Workspace | ChordContext::Jam),
            Self::Jam => matches!(ctx, ChordContext::Jam),
            Self::Workspace => matches!(ctx, ChordContext::Workspace),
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NormalVerb {
    Studio(StudioCommand),
    OpenSearch,

    CycleFocusNext,
    CycleFocusPrev,

    // ── Cursor Pie Radials (`Q`, `G`, `T`, `Z`, `V`) ──
    OpenTargetPie,
    OpenLeader(crate::RadialLeader),

    Target(TargetVerb),
    FitFrameZoom,
    GoBack,
}

/// Only these operations may reveal a pointed subject before acting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TargetVerb {
    MuteOrBypass,
    SoloTarget,
    ExactValueEntry,
    ResetDefault,
    RenameOrProperties,
    MidiLearn,
    AuditionTarget,
    DuplicateOrDerive,
    DeriveTransform,
    DeleteOrClear,
    DeleteContainer,
    ComposeOrCreate,
    ActivateOrOpen,
    PlayFromTarget,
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
    AddDir,
    RemoveDir,
    PickFolderDialog,
    ResetConfig,
    SaveConfig,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PropertyMove {
    NextRow,
    PrevRow,
    FirstRow,
    LastRow,
    PageUp,
    PageDown,
    NextGroup,
    PrevGroup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PropertyVerb {
    Navigate(PropertyMove),
    PickCycleBoundary,
    ActivateRow,
    Adjust(i8),
    ResetRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfirmVerb {
    AcceptDefault,
    SaveAndContinue,
    Confirm,
    Cancel,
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

impl FileHubExportVerb {
    pub(crate) const CUSTOM_BAR_STEP: i32 = 4;
}

impl TargetVerb {
    pub(crate) fn suspends_follow(self, canvas: Workspace) -> bool {
        canvas == Workspace::Pattern
            && matches!(
                self,
                Self::DeleteOrClear | Self::DuplicateOrDerive | Self::DeriveTransform
            )
    }
}
