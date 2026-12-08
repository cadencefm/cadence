//! Declarative command intents, generic scoped binding engine, and unified `COMMANDS` catalog.
//!
//! Single point of truth for keyboard dispatch, key-repeat gating, follow-suspension semantics,
//! prefix leader hints, `?` Help entries, and static Action Palette commands.

mod bindings;
mod catalog;

pub(crate) use bindings::{
    normalize_chord_key, resolve_arrange_views_prefix, resolve_chord_binding,
    resolve_confirm_binding, resolve_edit_binding, resolve_file_hub_export_binding,
    resolve_file_hub_save_binding, resolve_go_prefix, resolve_help_binding,
    resolve_inspect_binding, resolve_normal_binding, resolve_settings_binding,
    resolve_song_props_binding, resolve_transport_prefix, resolve_tutorial_binding,
    resolve_window_prefix, ARRANGE_VIEWS_PREFIX_BINDINGS, GO_PREFIX_BINDINGS,
    TRANSPORT_PREFIX_BINDINGS, WINDOW_PREFIX_BINDINGS,
};
#[cfg(test)]
pub(crate) use bindings::{
    CHORD_BINDINGS, CONFIRM_BINDINGS, EDIT_BINDINGS, FILE_HUB_EXPORT_BINDINGS,
    FILE_HUB_SAVE_BINDINGS, HELP_BINDINGS, INSPECT_BINDINGS, NORMAL_BINDINGS, SETTINGS_BINDINGS,
    SONG_PROPS_BINDINGS, TUTORIAL_BINDINGS,
};
pub use catalog::HELP_ENTRIES;
pub(crate) use catalog::{StaticPaletteOp, COMMANDS};

use crate::layout::DeckKind;
use crate::{App, KeyCode, KeyEvent, KeyModifiers, Workspace};

// ============================================================================
// Generic Scoped & Prefix Binding Engine (replaces 15 bespoke *Binding types)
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

/// Generic declarative keybinding shared across workspace decks, chords, and modal overlays.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScopedBinding<S, V> {
    pub scope: S,
    pub key: KeyCode,
    pub verb: V,
    pub repeatable: bool,
}

/// Generic declarative leader-chord / radial tag entry with optional footer hint label.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PrefixBinding<V> {
    pub key: KeyCode,
    pub verb: V,
    pub hint: Option<(&'static str, &'static str)>,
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

/// Resolve a leader chord entry in `table` for `code`.
pub(crate) fn resolve_prefix_binding<V: Copy>(
    table: &'static [PrefixBinding<V>],
    code: KeyCode,
) -> Option<V> {
    table.iter().find(|b| b.key == code).map(|b| b.verb)
}

// ============================================================================
// Workspace Deck Scopes
// ============================================================================

/// Focused deck context shared by Normal and in-place Stage/Compose (`e`) modes.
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
        Self::DetailLane,
        Self::DetailChannel,
        Self::DetailEffect,
        Self::DetailFilterEffect,
        Self::DetailInstrumentPanel,
        Self::DetailInstrumentPatchbay,
        Self::DetailInstrumentZones,
        Self::Global,
    ];

    /// Whether `e` from Normal enters in-place Stage/Compose Edit mode directly on this scope.
    pub(crate) const fn supports_edit_mode(self) -> bool {
        matches!(
            self,
            Self::ArrangePlacements
                | Self::PatternNotes
                | Self::PatternValues
                | Self::PatternRhythm
                | Self::PatternDerived
                | Self::PatternGenerator
                | Self::Mixer
                | Self::BankLaunch
                | Self::GraphComposition
                | Self::Sample
                | Self::Macros
                | Self::DevicesAudio
                | Self::DevicesMidi
                | Self::DetailPlacement
                | Self::DetailLane
                | Self::DetailChannel
                | Self::DetailEffect
                | Self::DetailFilterEffect
                | Self::DetailInstrumentPanel
                | Self::DetailInstrumentPatchbay
                | Self::DetailInstrumentZones
        )
    }
}

/// Set of [`NormalScope`]s a binding applies to, ordered by specificity:
/// [`ScopeSet::Exact`] (`3`) > group sets (`2`) > [`ScopeSet::Global`] (`1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeSet {
    Global,
    Exact(NormalScope),
    ArrangeAll,
    PatternAll,
    PatternOrMaterialBank,
    PatternParamEdit,
    MixerOrChannel,
    EffectOrChannel,
    GraphAll,
    DevicesAll,
    BankAll,
    InstrumentAll,
    ObjectDeck,
    StageSculpt,
    ControlEdit,
    Zoomable,
    ClipboardCanvas,
}

impl ScopeSet {
    pub(crate) const fn specificity_const(self) -> u8 {
        match self {
            Self::Exact(_) => 3,
            Self::Global => 1,
            _ => 2,
        }
    }

    pub(crate) const fn matches(self, scope: NormalScope) -> bool {
        match self {
            Self::Global => true,
            Self::Exact(target) => scope as u8 == target as u8,
            Self::ArrangeAll => matches!(
                scope,
                NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated
            ),
            Self::PatternAll => matches!(
                scope,
                NormalScope::PatternNotes
                    | NormalScope::PatternValues
                    | NormalScope::PatternRhythm
                    | NormalScope::PatternDerived
                    | NormalScope::PatternGenerator
            ),
            Self::PatternOrMaterialBank => matches!(
                scope,
                NormalScope::PatternNotes
                    | NormalScope::PatternValues
                    | NormalScope::PatternRhythm
                    | NormalScope::PatternDerived
                    | NormalScope::PatternGenerator
                    | NormalScope::BankMaterial
            ),
            Self::PatternParamEdit => matches!(
                scope,
                NormalScope::PatternDerived | NormalScope::PatternGenerator
            ),
            Self::MixerOrChannel => {
                matches!(scope, NormalScope::Mixer | NormalScope::DetailChannel)
            }
            Self::EffectOrChannel => matches!(
                scope,
                NormalScope::DetailEffect
                    | NormalScope::DetailFilterEffect
                    | NormalScope::DetailChannel
            ),
            Self::GraphAll => matches!(
                scope,
                NormalScope::GraphSignal | NormalScope::GraphComposition
            ),
            Self::DevicesAll => {
                matches!(scope, NormalScope::DevicesAudio | NormalScope::DevicesMidi)
            }
            Self::BankAll => matches!(scope, NormalScope::BankLaunch | NormalScope::BankMaterial),
            Self::InstrumentAll => matches!(
                scope,
                NormalScope::DetailInstrumentPanel
                    | NormalScope::DetailInstrumentPatchbay
                    | NormalScope::DetailInstrumentZones
            ),
            Self::ObjectDeck => matches!(
                scope,
                NormalScope::DetailPlacement
                    | NormalScope::DetailLane
                    | NormalScope::DetailChannel
                    | NormalScope::DetailEffect
                    | NormalScope::DetailFilterEffect
                    | NormalScope::DetailInstrumentPanel
                    | NormalScope::DetailInstrumentPatchbay
                    | NormalScope::DetailInstrumentZones
            ),
            Self::StageSculpt => matches!(
                scope,
                NormalScope::DetailEffect
                    | NormalScope::DetailFilterEffect
                    | NormalScope::DetailInstrumentPanel
            ),
            Self::ControlEdit => matches!(
                scope,
                NormalScope::DetailPlacement
                    | NormalScope::DetailLane
                    | NormalScope::DetailChannel
                    | NormalScope::DetailInstrumentZones
                    | NormalScope::DevicesAudio
                    | NormalScope::DevicesMidi
                    | NormalScope::Sample
            ),
            Self::Zoomable => matches!(
                scope,
                NormalScope::ArrangePlacements
                    | NormalScope::ArrangeEvaluated
                    | NormalScope::PatternNotes
                    | NormalScope::PatternValues
                    | NormalScope::PatternRhythm
                    | NormalScope::PatternDerived
                    | NormalScope::PatternGenerator
                    | NormalScope::Sample
            ),
            Self::ClipboardCanvas => matches!(
                scope,
                NormalScope::ArrangePlacements
                    | NormalScope::PatternNotes
                    | NormalScope::PatternValues
                    | NormalScope::PatternRhythm
                    | NormalScope::PatternDerived
                    | NormalScope::PatternGenerator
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
// Global Chord & Modal Sub-Mode Scopes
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

/// Combined modifier + context scope for `Ctrl` / `Ctrl+Shift` chords.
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
// Domain Command Verbs & Unified `CommandIntent`
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NormalVerb {
    ToggleFromHere,
    EnterEdit,
    EnterArrangeViews,
    EnterGo,
    EnterTransport,
    EnterWindow,
    OpenPalette,
    OpenHelp,
    OpenSearch,
    TogglePlay,
    UndoOrPopStaged,
    Redo,
    ToggleStage,
    ToggleMidiLearn,
    ToggleMidiRecord,
    BeginCreate,
    BrowseSamples,
    OpenLinksMenu,
    OpenRadial,
    RepeatLast,
    ToggleSongLoop,
    BackspaceAction,

    CycleFocusNext,
    CycleFocusPrev,
    ZoomIn,
    ZoomOut,

    MoveLeft,
    MoveRight,
    MoveDown,
    MoveUp,
    NavigatePagePrev,
    NavigatePageNext,
    NavigateEdgeStart,
    NavigateEdgeEnd,
    JumpPrev,
    JumpNext,
    JumpBarPrev,
    JumpBarNext,
    CyclePatternSourcePrev,
    CyclePatternSourceNext,
    JumpSectionPrev,
    JumpSectionNext,
    MixerPagePrev,
    MixerPageNext,
    OpenCurrent,

    Yank,
    PasteAfter,
    PasteBefore,

    EnterStepInsert,
    DerivePattern,
    EditPattern,
    FreezePattern,
    ForkPattern,
    InspectPattern,
    AuditionPattern,
    ClearStepOrDeletePattern,

    DuplicatePlacement,
    EditArrangeTarget,
    DeleteArrangeTarget,
    SetLoopStart,
    SetLoopEnd,
    ToggleLaneMute,
    ToggleLaneSolo,
    ToggleFoldSharedLanes,

    ClearChannelMeters,
    ToggleMixerInsertBypass,
    ChannelBypassOrJumpPrev,
    MoveMixerInsert,
    OpenSelectedChannel,
    CreateChannel,
    CreateEffect,
    OpenMixerAddPicker,
    CreateSend,
    CreateDuck,
    RenameMixerTarget,
    RenameChannelTarget,
    RenameEffect,
    MoveFocusedEffect,
    DeleteChannel,
    DeleteEffect,
    ToggleChannelMute,
    ToggleChannelSolo,
    ToggleEffectBypass,
    OpenFilterGrooves,
    ForkFilterGroove,

    OpenPresetBrowser,
    AuditionLane,
    LaneReplaceOrRename,
    LaneAddTransform,
    LaneDelete,
    ChainBypassOrJumpPrev,
    PlacementReplace,
    PlacementAddTransform,
    PlacementVary,
    PlacementFork,
    PlacementOpenLocal,
    PlacementClearExceptions,
    PlacementAudition,

    TakeToggleVisualMark,
    TakeDiscard,
    TakeLoadFile,

    GraphToggleMode,
    GraphRouteOutput,
    GraphOpenAddPicker,
    GraphAddModulation,
    GraphUnlinkAll,
    CompAddTransform,
    CompEditNode,

    DevicesPrevTab,
    DevicesNextTab,
    AudioRescanDevices,
    MidiAddMapping,
    MidiCycleProfileNext,
    MidiCycleProfilePrev,
    MidiRescanPorts,
    MidiToggleMappingInvert,
    MidiClearUserMappings,

    MacroSelectSlot(u8),
    MacroAddBinding,
    MacroRename,
    MacroInvertBinding,
    MacroClear,

    BankToggleMode,
    BankAddLaunchOrLane,
    BankEditLaunchable,
    BankDropLaunchable,
    BankAuditionLaunch,

    SampleScrubCoarsePrev,
    SampleScrubCoarseNext,
    SampleToggleZeroSnap,
    SampleClearSlices,
    SampleRenameSlice,
    SampleAuditionSlice,
    SampleBrowseAssign,
    SampleOpenEditPicker,
    SampleTrim,
    SampleNormalize,
    SampleSliceToKit,
    SampleWriteRiffMetadata,

    RackPrevTab,
    RackNextTab,
    RackAudition,
    RackRouteOutput,
    RackDeleteInstrument,
    RackRenameFocused,
    RackOpenWaveform,
    RackTogglePin,
    RackPanelPrevPill,
    RackPanelNextPill,
    RackAddModule,
    RackPatchbayPrevCable,
    RackPatchbayNextCable,
    RackPatchbayConnect,
    RackPatchbayEditCableAmount,
    RackAddZone,
    RackDuplicateZone,

    DeleteOrUnlink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MacrosEditKey {
    LeftFine,
    RightFine,
    LeftCoarse,
    RightCoarse,
    DownFine,
    UpFine,
    DownCoarse,
    UpCoarse,
    StepBindingPrev,
    StepBindingNext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EditVerb {
    TogglePlay,
    UndoOrPopStaged,
    Redo,
    OpenRadial,
    RepeatLast,
    ToggleFromHere,
    Audition,
    ToggleMidiLearn,
    ToggleMidiRecord,
    ExitAndCycleFocusNext,
    ExitAndCycleFocusPrev,
    ExactOrActivate,
    ResetFocused,
    ZoomIn,
    ZoomOut,

    AdjustScalar { direction: i8, coarse: bool },
    StepRowNext,
    StepRowPrev,
    ReorderDown,
    ReorderUp,
    JumpGroupNext,
    JumpGroupPrev,

    ToggleMute,
    ToggleSolo,
    ToggleInsertBypass,
    ChannelBypassOrJumpPrev,
    ChainBypassOrJumpPrev,
    InvertMacroRange,
    MacroSelectSlot(u8),
    MoveChannel(i8),
    RackPanelStepPill(i8),
    MacrosAxis(MacrosEditKey),

    CycleCableNext,
    CycleCablePrev,
    PatchbayConnect,
    PatchbayCut,
    PatchbayPin,

    MovePlacementHoriz { direction: i8, coarse: bool },
    MovePlacementLaneOrReorder(isize),
    ResizePlacement { direction: i8, coarse: bool },
    DuplicatePlacement,
    DeletePlacement,
    EditArrangeTarget,
    TogglePlacementScope,
    SilenceLaneAtCursor,
    CaptureIntoSection,
    DetachSectionAtCursor,
    WrapPlacementChain,

    EditNotePitch { direction: i8, octave: bool },
    EditNoteGate { direction: i8, coarse: bool },
    EditNoteVelocity { direction: i8, coarse: bool },
    EditNoteRetrigger(i8),
    EditNoteOffset { direction: i8, grid: bool },
    EditAccidental(i8),
    CycleStepCondition(i8),
    AddSubStepEvent,
    SubdivideStep,
    StepNoteVoice(isize),
    DeleteSelectedVoice,
    ClearCurrentStep,
    SwitchToStepInsert,
    ComposePetal(char),
    ComposeDuration(char),
    ComposeToggleTupletPrompt,
    ComposeTieMerge,
    ComposeCycleVoicing,
    ComposeTonnetz(cadence_core::music::NeoRiemannianOp),
    TogglePatternGhosts,

    EditValue { direction: i8, coarse: bool },
    SlideValuePoint { direction: i8, coarse: bool },
    BeginValueMode,
    DeleteValuePoint,

    StepPatternCursor(isize),
    ToggleRhythmHit,

    JumpEventNext,
    JumpEventPrev,
    JumpBarPrev,
    JumpBarNext,
    EditPatternDef,

    CompAddTransform,
    CompRemoveTransform,
    CompEditNode,

    SampleCropStart,
    SampleCropEnd,
    SampleLoopStart,
    SampleLoopEnd,
    SampleCycleLoopMode,
    SampleToggleSnap,
    SampleSplit,
    SampleDeleteSlice,
    SampleClearSlices,
    SampleAutoSlice,
    SampleGridSlice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChordVerb {
    CancelOrQuit,
    ToggleJam,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenPalette,
    ToggleHelp,
    Undo,
    Redo,
    OpenFileHubQuick,
    OpenSaveAs,
    OpenExport,
    OpenSongProperties,
    OpenSettings,
    BrowseSamples,
    BeginCreate,
    SaveConfig,
    SaveActive,
    EnterWindowPrefix,
    FocusDeck(DeckKind),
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
    EnterEdit,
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
    Undo,
    Redo,
    EnterEdit,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GoVerb {
    Deck(DeckKind),
    EnterJam,
    FileHub,
    LinksMenu,
    SongProperties,
    Settings,
    BrowseSamples,
    FollowSource,
    EdgeStart,
    EdgeEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TransportVerb {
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
    RestartLoop,
    ToggleAudioRecord,
    OpenRecordDialog,
    CycleInputMonitor,
    CueCursor,
    PlayCursor,
    ClearMeters,
    OpenBounceDialog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WindowVerb {
    CycleFocus,
    ZoomActive,
    TogglePin,
    CloseDeck,
    OnlyDeck,
    FocusLeft,
    FocusDown,
    FocusUp,
    FocusRight,
    ZoomViewIn,
    ZoomViewOut,
    ZoomViewReset,
    LayoutPreset(u8),
}

/// Unified typed command intent resolved from a key event, leader chord, or palette invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CommandIntent {
    Normal(NormalVerb),
    Edit(EditVerb),
    Chord(ChordVerb),
}

/// How an intent interacts with viewport `FollowMode` on timeline/pattern canvases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FollowEffect {
    /// Keep Follow active (sound/mixer tweaks, transport, global toggles).
    Keep,
    /// Suspend Follow at current cursor (absolute jump or step mutation).
    Suspend,
    /// Seed cursor from live playhead before suspending Follow (relative motion).
    SeedAndSuspend,
}

impl CommandIntent {
    /// Authoritative Follow-suspension policy derived directly from the resolved [`CommandIntent`]
    /// instead of duplicating raw keycode lists in `follow.rs`.
    pub(crate) fn follow_effect(
        self,
        ws: Workspace,
        evaluated_arrange: bool,
        value_canvas: bool,
    ) -> FollowEffect {
        if ws == Workspace::Mixer {
            return FollowEffect::Keep;
        }
        match self {
            Self::Chord(_) => FollowEffect::Keep,
            Self::Normal(v) => match v {
                NormalVerb::MoveLeft
                | NormalVerb::MoveRight
                | NormalVerb::MoveDown
                | NormalVerb::MoveUp
                | NormalVerb::NavigatePagePrev
                | NormalVerb::NavigatePageNext
                | NormalVerb::JumpBarPrev
                | NormalVerb::JumpBarNext
                | NormalVerb::JumpSectionPrev
                | NormalVerb::JumpSectionNext
                | NormalVerb::CyclePatternSourcePrev
                | NormalVerb::CyclePatternSourceNext => FollowEffect::SeedAndSuspend,
                NormalVerb::JumpNext | NormalVerb::JumpPrev
                    if ws == Workspace::Pattern || evaluated_arrange =>
                {
                    FollowEffect::SeedAndSuspend
                }
                NormalVerb::NavigateEdgeStart | NormalVerb::NavigateEdgeEnd => {
                    FollowEffect::Suspend
                }
                NormalVerb::DeleteOrUnlink
                | NormalVerb::ClearStepOrDeletePattern
                | NormalVerb::EnterStepInsert
                | NormalVerb::RepeatLast
                    if ws == Workspace::Pattern =>
                {
                    FollowEffect::Suspend
                }
                NormalVerb::OpenCurrent if ws == Workspace::Pattern && value_canvas => {
                    FollowEffect::Suspend
                }
                _ => FollowEffect::Keep,
            },
            Self::Edit(v) => match v {
                EditVerb::JumpEventNext
                | EditVerb::JumpEventPrev
                | EditVerb::JumpBarPrev
                | EditVerb::JumpBarNext
                    if ws == Workspace::Pattern =>
                {
                    FollowEffect::SeedAndSuspend
                }
                EditVerb::MovePlacementHoriz { .. }
                | EditVerb::MovePlacementLaneOrReorder(_)
                | EditVerb::ResizePlacement { .. }
                | EditVerb::DuplicatePlacement
                | EditVerb::DeletePlacement
                | EditVerb::TogglePlacementScope
                | EditVerb::CaptureIntoSection
                | EditVerb::AdjustScalar { .. }
                | EditVerb::StepRowNext
                | EditVerb::StepRowPrev
                | EditVerb::ReorderDown
                | EditVerb::ReorderUp
                | EditVerb::EditNotePitch { .. }
                | EditVerb::EditNoteGate { .. }
                | EditVerb::EditNoteVelocity { .. }
                | EditVerb::EditAccidental(_)
                | EditVerb::CycleStepCondition(_)
                | EditVerb::DeleteSelectedVoice
                | EditVerb::ClearCurrentStep
                | EditVerb::SwitchToStepInsert
                | EditVerb::ComposePetal(_)
                | EditVerb::ComposeTieMerge
                | EditVerb::ComposeCycleVoicing
                | EditVerb::ComposeTonnetz(_)
                | EditVerb::EditValue { .. }
                | EditVerb::SlideValuePoint { .. }
                | EditVerb::BeginValueMode
                | EditVerb::DeleteValuePoint
                | EditVerb::StepPatternCursor(_)
                | EditVerb::ToggleRhythmHit
                | EditVerb::ExactOrActivate
                | EditVerb::ResetFocused
                | EditVerb::RepeatLast => FollowEffect::Suspend,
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
        let scope = self.normal_scope();
        if self.is_edit() {
            resolve_edit_binding(scope, key.code).map(|b| CommandIntent::Edit(b.verb))
        } else {
            resolve_normal_binding(scope, key.code).map(|b| CommandIntent::Normal(b.verb))
        }
    }
}
