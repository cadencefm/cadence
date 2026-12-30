//! Declarative command intents, generic scoped binding engine, and unified `COMMANDS` catalog.
//!
//! Single point of truth for modeless Bimanual Left-Hand Cluster + Mouse dispatch, Full CUA
//! shortcuts, key-repeat gating, follow-suspension semantics, `?` Help entries, and Action Palette.

mod bindings;
pub(crate) mod browser;
mod catalog;
pub(crate) mod dialog;
mod help;
pub(crate) mod performance;
mod shortcuts;
pub(crate) use bindings::{BloomAction, BloomMode};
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
pub(crate) use catalog::{StaticPaletteOp, COMMANDS};

use crate::{App, KeyCode, KeyEvent, KeyModifiers, Workspace};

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
    PauseAndFade,
    ToggleTakeArmed,
    RestartLoop,
    ToggleAudioRecord,
    OpenRecordDialog,
    CycleInputMonitor,
    CueCursor { play: bool },
    ClearMeters,
    OpenBounceDialog,
}

impl App {
    pub(crate) fn execute_transport(
        &mut self,
        command: TransportCommand,
    ) -> anyhow::Result<crate::Outcome> {
        match command {
            TransportCommand::ToggleFollow => Ok(self.toggle_follow()),
            TransportCommand::CueBar => self.begin_cue_bar_value_input(),
            TransportCommand::LoopSection => self.loop_section_at_cursor(),
            TransportCommand::ClearLoop => self.clear_loop_region(),
            TransportCommand::CancelAllPending => self.cancel_pending(true),
            TransportCommand::CycleLaunchBoundary => self.cycle_launch_boundary(1),
            TransportCommand::OpenCyclePicker => self.open_cycle_boundary_picker(),
            TransportCommand::ToggleEditTiming => self.toggle_edit_timing(),
            TransportCommand::CycleEndRule => self.set_end_rule(self.end_rule().next()),
            TransportCommand::Stop => self.apply_stop(),
            TransportCommand::PauseAndFade => self.pause_and_fade(),
            TransportCommand::ToggleTakeArmed => self.toggle_take_armed(),
            TransportCommand::RestartLoop => self.apply_restart_loop(),
            TransportCommand::ToggleAudioRecord => self.toggle_audio_recording(),
            TransportCommand::OpenRecordDialog => self.open_record_dialog(),
            TransportCommand::CycleInputMonitor => self.cycle_input_monitor(),
            TransportCommand::CueCursor { play } => self.cue_selection(play),
            TransportCommand::ClearMeters => Ok(self.clear_meters(None)),
            TransportCommand::OpenBounceDialog => self.open_bounce_dialog(),
        }
    }
}

// ============================================================================
// Generic Scoped Binding Engine
// ============================================================================

/// Scope predicate with specificity precedence (`higher u8` wins on overlap).
pub(crate) trait BindingScope: Copy {
    type Context: Copy;
    fn matches(self, ctx: Self::Context) -> bool;
    fn specificity(self) -> u8;
    /// The modifiers this scope asks for, as its label shows them.
    fn modifiers(self) -> KeyModifiers;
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

    fn modifiers(self) -> KeyModifiers {
        KeyModifiers::NONE
    }
}

/// Asks for Shift, or takes the key with or without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShiftScope {
    pub shifted: bool,
}

impl BindingScope for ShiftScope {
    type Context = bool;

    fn matches(self, shifted: bool) -> bool {
        !self.shifted || shifted
    }

    fn specificity(self) -> u8 {
        1 + u8::from(self.shifted)
    }

    fn modifiers(self) -> KeyModifiers {
        if self.shifted {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        }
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

/// What a lens shows, so what mute, solo and audition reach when its selection cannot answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LensSubject {
    /// One rack's strip, chain or parts.
    RackItem,
    /// Lanes and what they play.
    Lane,
    /// A phrase, an insert or the whole song, heard through the rack that plays it.
    Track,
}

impl NormalScope {
    /// What the lens gives a verb to act on.
    pub(crate) const fn subject(self) -> LensSubject {
        match self {
            Self::Mixer
            | Self::DetailRackBus
            | Self::DetailRackPanel
            | Self::DetailRackPatchbay
            | Self::DetailRackZones => LensSubject::RackItem,
            Self::ArrangePlacements | Self::ArrangeEvaluated | Self::Bank | Self::Orbit => {
                LensSubject::Lane
            }
            Self::PatternNotes
            | Self::PatternValues
            | Self::PatternRhythm
            | Self::PatternDerived
            | Self::PatternGenerator
            | Self::Take
            | Self::GraphSignal
            | Self::GraphComposition
            | Self::Sample
            | Self::Macros
            | Self::DevicesAudio
            | Self::DevicesMidi
            | Self::DetailEffect
            | Self::DetailFilterEffect
            | Self::Global => LensSubject::Track,
        }
    }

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

    fn modifiers(self) -> KeyModifiers {
        if self.shifted {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        }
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

    fn modifiers(self) -> KeyModifiers {
        if self.modifier == ChordMod::CtrlShift {
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        } else {
            KeyModifiers::CONTROL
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

    fn modifiers(self) -> KeyModifiers {
        KeyModifiers::NONE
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

    FocusDeck(crate::DeckKind),
    CycleFocusNext,
    CycleFocusPrev,

    // ── Cursor Pie Radials (`Q`, `G`, `T`, `Z`, `V`) ──
    OpenTargetPie,
    OpenLeader(crate::RadialLeader),

    // ── Hover-First Left-Hand Studio Verbs (`WASD` Cluster + `0` / `=`) ──
    MuteOrBypass,
    SoloTarget,
    ExactValueEntry,
    ResetDefault,
    RenameOrProperties,
    MidiLearn,
    AuditionTarget,
    DuplicateOrDerive,
    DeriveTransform,
    FitFrameZoom,
    DeleteOrClear,
    DeleteContainer,
    ComposeOrCreate,
    ActivateOrOpen,
    GoBack,

    // ── Transport ──
    TogglePlay,
    PauseAndFade,
    ToggleSongLoop,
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
pub(crate) enum ConfirmVerb {
    Primary,
    SaveAndContinue,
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
}

impl CommandIntent {
    /// Authoritative Follow-suspension policy derived directly from the resolved [`CommandIntent`].
    pub(crate) fn follow_effect(self, ws: Workspace) -> FollowEffect {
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
        if !self.is_normal()
            || unlearns_midi(self.midi().learn_target().is_some(), key)
            || self
                .bloom_input()
                .is_some_and(|mode| mode.action(key).is_some())
        {
            return None;
        }
        resolve_normal_binding(self.normal_scope(), key).map(|b| CommandIntent::Normal(b.verb))
    }
}
