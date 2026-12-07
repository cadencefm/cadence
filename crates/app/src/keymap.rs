//! Declarative keymap tables for `Mode::Normal`, `Mode::Edit`, global `Ctrl`/`Ctrl+Shift`
//! chords, prefix menus (`g`, `t`, `z`/`Ctrl+w`, `v`), and modal overlays.
//!
//! Single point of truth for modal key resolution, per-binding key-repeat policy, prefix hints,
//! and conflict-checked scope coverage across every deck and overlay.
use crate::arrangement::ArrangeView;
use crate::layout::DeckKind;
use crate::{KeyCode, KeyEvent, KeyModifiers};

/// Focused deck context shared by `Mode::Normal` and `Mode::Edit`.
///
/// Computed once per keystroke from `&App` so bindings declare their exact applicability
/// rather than scattering boolean focus ladders across handlers.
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

    /// Whether `e` from `Mode::Normal` enters `Mode::Edit` directly on this scope.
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
/// [`ScopeSet::Exact`] (3) > group sets (2) > [`ScopeSet::Global`] (1).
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
    ControlEdit,
    Zoomable,
    ClipboardCanvas,
}

impl ScopeSet {
    pub(crate) const fn specificity(self) -> u8 {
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
            Self::ControlEdit => matches!(
                scope,
                NormalScope::DetailPlacement
                    | NormalScope::DetailLane
                    | NormalScope::DetailChannel
                    | NormalScope::DetailEffect
                    | NormalScope::DetailFilterEffect
                    | NormalScope::DetailInstrumentPanel
                    | NormalScope::DetailInstrumentZones
                    | NormalScope::Macros
                    | NormalScope::DevicesAudio
                    | NormalScope::DevicesMidi
                    | NormalScope::Mixer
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

/// Logical verb dispatched by a `Mode::Normal` keybinding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NormalVerb {
    // Global prefixes, modals, transport & history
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
    OpenContextMenu,
    RepeatLast,
    ToggleSongLoop,
    BackspaceAction,

    // Deck focus & zoom
    CycleFocusNext,
    CycleFocusPrev,
    ZoomIn,
    ZoomOut,

    // Directional navigation (never mutates project or config state)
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

    // Clipboard
    Yank,
    PasteAfter,
    PasteBefore,

    // Pattern actions & inspection
    EnterStepInsert,
    DerivePattern,
    EditPattern,
    FreezePattern,
    ForkPattern,
    InspectPattern,
    AuditionPattern,
    ClearStepOrDeletePattern,

    // Arrange verbs
    DuplicatePlacement,
    EditArrangeTarget,
    DeleteArrangeTarget,
    SetLoopStart,
    SetLoopEnd,
    ToggleLaneMute,
    ToggleLaneSolo,
    ToggleFoldSharedLanes,

    // Mixer & Channel/Effect verbs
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

    // Instrument / Lane / Placement verbs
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

    // Take deck verbs
    TakeToggleVisualMark,
    TakeDiscard,
    TakeLoadFile,

    // Graph deck verbs (Signal & Composition)
    GraphToggleMode,
    GraphRouteOutput,
    GraphOpenAddPicker,
    GraphAddModulation,
    GraphUnlinkAll,
    CompAddTransform,
    CompEditNode,

    // Devices deck verbs (Audio & MIDI)
    DevicesPrevTab,
    DevicesNextTab,
    AudioRescanDevices,
    MidiAddMapping,
    MidiCycleProfileNext,
    MidiCycleProfilePrev,
    MidiRescanPorts,
    MidiToggleMappingInvert,
    MidiClearUserMappings,

    // Macros deck verbs
    MacroSelectSlot(u8),
    MacroAddBinding,
    MacroRename,
    MacroInvertBinding,
    MacroClear,

    // Bank deck verbs
    BankToggleMode,
    BankAddLaunchOrLane,
    BankEditLaunchable,
    BankDropLaunchable,
    BankAuditionLaunch,

    // Sample deck verbs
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

    // Rack (Instrument) deck verbs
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

    // Context-sensitive delete / unlink (`x`)
    DeleteOrUnlink,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NormalBinding {
    pub scope: ScopeSet,
    pub key: KeyCode,
    pub verb: NormalVerb,
    pub repeatable: bool,
}

const fn bind(scope: ScopeSet, key: KeyCode, verb: NormalVerb, repeatable: bool) -> NormalBinding {
    NormalBinding {
        scope,
        key,
        verb,
        repeatable,
    }
}

const fn ch(c: char) -> KeyCode {
    KeyCode::Char(c)
}

/// Authoritative `Mode::Normal` keymap table.
///
/// Resolution picks the single highest-specificity matching binding for `(scope, key)`.
/// Continuous sculpting lives exclusively in `Mode::Edit` (`e`) so browsing in `Normal`
/// never mutates parameters, faders, notes, or placements.
pub(crate) const NORMAL_BINDINGS: &[NormalBinding] = &[
    // --- Global prefixes, modals, transport & history ---
    bind(
        ScopeSet::Global,
        ch('\''),
        NormalVerb::ToggleFromHere,
        false,
    ),
    bind(ScopeSet::Global, ch('e'), NormalVerb::EnterEdit, false),
    bind(ScopeSet::Global, ch('&'), NormalVerb::OpenLinksMenu, false),
    bind(ScopeSet::Global, ch('g'), NormalVerb::EnterGo, false),
    bind(ScopeSet::Global, ch('t'), NormalVerb::EnterTransport, false),
    bind(ScopeSet::Global, ch('z'), NormalVerb::EnterWindow, false),
    bind(ScopeSet::Global, ch(':'), NormalVerb::OpenPalette, false),
    bind(ScopeSet::Global, ch('?'), NormalVerb::OpenHelp, false),
    bind(ScopeSet::Global, ch('/'), NormalVerb::OpenSearch, false),
    bind(ScopeSet::Global, ch(' '), NormalVerb::TogglePlay, false),
    bind(ScopeSet::Global, ch('u'), NormalVerb::UndoOrPopStaged, true),
    bind(ScopeSet::Global, ch('U'), NormalVerb::Redo, true),
    bind(ScopeSet::Global, ch('S'), NormalVerb::ToggleStage, false),
    bind(
        ScopeSet::Global,
        ch('M'),
        NormalVerb::ToggleMidiLearn,
        false,
    ),
    bind(
        ScopeSet::Global,
        ch('R'),
        NormalVerb::ToggleMidiRecord,
        false,
    ),
    bind(ScopeSet::Global, ch('n'), NormalVerb::BeginCreate, false),
    bind(ScopeSet::Global, ch('B'), NormalVerb::BrowseSamples, false),
    bind(
        ScopeSet::Global,
        ch(';'),
        NormalVerb::OpenContextMenu,
        false,
    ),
    bind(ScopeSet::Global, ch('@'), NormalVerb::RepeatLast, false),
    bind(
        ScopeSet::Global,
        ch('\\'),
        NormalVerb::ToggleSongLoop,
        false,
    ),
    bind(
        ScopeSet::Global,
        KeyCode::Backspace,
        NormalVerb::BackspaceAction,
        true,
    ),
    // --- Deck focus & direct open ---
    bind(
        ScopeSet::Global,
        KeyCode::Tab,
        NormalVerb::CycleFocusNext,
        true,
    ),
    bind(
        ScopeSet::Global,
        KeyCode::BackTab,
        NormalVerb::CycleFocusPrev,
        true,
    ),
    bind(
        ScopeSet::Global,
        KeyCode::Enter,
        NormalVerb::OpenCurrent,
        false,
    ),
    // --- Universal directional & structural navigation ---
    bind(ScopeSet::Global, ch('h'), NormalVerb::MoveLeft, true),
    bind(ScopeSet::Global, KeyCode::Left, NormalVerb::MoveLeft, true),
    bind(ScopeSet::Global, ch('l'), NormalVerb::MoveRight, true),
    bind(
        ScopeSet::Global,
        KeyCode::Right,
        NormalVerb::MoveRight,
        true,
    ),
    bind(ScopeSet::Global, ch('j'), NormalVerb::MoveDown, true),
    bind(ScopeSet::Global, KeyCode::Down, NormalVerb::MoveDown, true),
    bind(ScopeSet::Global, ch('k'), NormalVerb::MoveUp, true),
    bind(ScopeSet::Global, KeyCode::Up, NormalVerb::MoveUp, true),
    bind(
        ScopeSet::Global,
        KeyCode::PageUp,
        NormalVerb::NavigatePagePrev,
        true,
    ),
    bind(
        ScopeSet::Global,
        KeyCode::PageDown,
        NormalVerb::NavigatePageNext,
        true,
    ),
    bind(
        ScopeSet::Global,
        ch('0'),
        NormalVerb::NavigateEdgeStart,
        true,
    ),
    bind(ScopeSet::Global, ch('$'), NormalVerb::NavigateEdgeEnd, true),
    bind(ScopeSet::Global, ch('G'), NormalVerb::NavigateEdgeEnd, true),
    bind(
        ScopeSet::Global,
        KeyCode::End,
        NormalVerb::NavigateEdgeEnd,
        true,
    ),
    bind(ScopeSet::Global, ch('w'), NormalVerb::JumpNext, true),
    bind(ScopeSet::Global, ch('b'), NormalVerb::JumpPrev, true),
    bind(ScopeSet::Global, ch('x'), NormalVerb::DeleteOrUnlink, false),
    // --- Zoomable timelines ---
    bind(ScopeSet::Zoomable, ch('='), NormalVerb::ZoomIn, true),
    bind(ScopeSet::Zoomable, ch('+'), NormalVerb::ZoomIn, true),
    bind(ScopeSet::Zoomable, ch('-'), NormalVerb::ZoomOut, true),
    // --- Clipboard canvases (Arrange Placements & Pattern) ---
    bind(ScopeSet::ClipboardCanvas, ch('y'), NormalVerb::Yank, true),
    bind(
        ScopeSet::ClipboardCanvas,
        ch('p'),
        NormalVerb::PasteAfter,
        false,
    ),
    bind(
        ScopeSet::ClipboardCanvas,
        ch('P'),
        NormalVerb::PasteBefore,
        false,
    ),
    // --- Arrange (Placements + Evaluated Overview/Roll) ---
    bind(
        ScopeSet::ArrangeAll,
        ch('v'),
        NormalVerb::EnterArrangeViews,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('H'),
        NormalVerb::JumpSectionPrev,
        true,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('L'),
        NormalVerb::JumpSectionNext,
        true,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('d'),
        NormalVerb::DuplicatePlacement,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('r'),
        NormalVerb::EditArrangeTarget,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('X'),
        NormalVerb::DeleteArrangeTarget,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('m'),
        NormalVerb::ToggleLaneMute,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('s'),
        NormalVerb::ToggleLaneSolo,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('f'),
        NormalVerb::ToggleFoldSharedLanes,
        false,
    ),
    bind(
        ScopeSet::ArrangeAll,
        ch('['),
        NormalVerb::SetLoopStart,
        true,
    ),
    bind(ScopeSet::ArrangeAll, ch(']'), NormalVerb::SetLoopEnd, true),
    // --- Pattern (all 6 pattern views) + Bank Material ---
    bind(ScopeSet::PatternAll, ch('{'), NormalVerb::JumpBarPrev, true),
    bind(ScopeSet::PatternAll, ch('}'), NormalVerb::JumpBarNext, true),
    bind(
        ScopeSet::PatternAll,
        ch('i'),
        NormalVerb::EnterStepInsert,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('X'),
        NormalVerb::ClearStepOrDeletePattern,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('d'),
        NormalVerb::DerivePattern,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('r'),
        NormalVerb::EditPattern,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('F'),
        NormalVerb::FreezePattern,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('f'),
        NormalVerb::ForkPattern,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('I'),
        NormalVerb::InspectPattern,
        false,
    ),
    bind(
        ScopeSet::PatternOrMaterialBank,
        ch('A'),
        NormalVerb::AuditionPattern,
        false,
    ),
    // Pattern Derived horizontal SOURCES: chip cycling
    bind(
        ScopeSet::Exact(NormalScope::PatternDerived),
        ch('H'),
        NormalVerb::CyclePatternSourcePrev,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::PatternDerived),
        ch('L'),
        NormalVerb::CyclePatternSourceNext,
        true,
    ),
    // --- Mixer & Channel / Effect decks ---
    bind(
        ScopeSet::MixerOrChannel,
        ch('C'),
        NormalVerb::ClearChannelMeters,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('c'),
        NormalVerb::CreateChannel,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('f'),
        NormalVerb::CreateEffect,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('a'),
        NormalVerb::OpenMixerAddPicker,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('d'),
        NormalVerb::CreateDuck,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('X'),
        NormalVerb::DeleteChannel,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('m'),
        NormalVerb::ToggleChannelMute,
        false,
    ),
    bind(
        ScopeSet::MixerOrChannel,
        ch('s'),
        NormalVerb::ToggleChannelSolo,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('H'),
        NormalVerb::MixerPagePrev,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('L'),
        NormalVerb::MixerPageNext,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('b'),
        NormalVerb::ToggleMixerInsertBypass,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('v'),
        NormalVerb::MoveMixerInsert,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('o'),
        NormalVerb::OpenSelectedChannel,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('w'),
        NormalVerb::CreateSend,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('r'),
        NormalVerb::RenameMixerTarget,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('b'),
        NormalVerb::ChannelBypassOrJumpPrev,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('r'),
        NormalVerb::RenameChannelTarget,
        false,
    ),
    bind(
        ScopeSet::EffectOrChannel,
        ch('v'),
        NormalVerb::MoveFocusedEffect,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('r'),
        NormalVerb::RenameEffect,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('r'),
        NormalVerb::RenameEffect,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('X'),
        NormalVerb::DeleteEffect,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('X'),
        NormalVerb::DeleteEffect,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('m'),
        NormalVerb::ToggleEffectBypass,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('m'),
        NormalVerb::ToggleEffectBypass,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('P'),
        NormalVerb::OpenFilterGrooves,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('f'),
        NormalVerb::ForkFilterGroove,
        false,
    ),
    // --- Instrument (Rack) shared & tab-specific keys ---
    bind(
        ScopeSet::InstrumentAll,
        ch('P'),
        NormalVerb::OpenPresetBrowser,
        false,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('H'),
        NormalVerb::RackPrevTab,
        true,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('L'),
        NormalVerb::RackNextTab,
        true,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('A'),
        NormalVerb::RackAudition,
        false,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('o'),
        NormalVerb::RackRouteOutput,
        false,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('X'),
        NormalVerb::RackDeleteInstrument,
        false,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('r'),
        NormalVerb::RackRenameFocused,
        false,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('W'),
        NormalVerb::RackOpenWaveform,
        false,
    ),
    bind(
        ScopeSet::InstrumentAll,
        ch('p'),
        NormalVerb::RackTogglePin,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch('['),
        NormalVerb::RackPanelPrevPill,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch(']'),
        NormalVerb::RackPanelNextPill,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch('a'),
        NormalVerb::RackAddModule,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('['),
        NormalVerb::RackPatchbayPrevCable,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('b'),
        NormalVerb::RackPatchbayPrevCable,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch(']'),
        NormalVerb::RackPatchbayNextCable,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('w'),
        NormalVerb::RackPatchbayNextCable,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('a'),
        NormalVerb::RackAddModule,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('c'),
        NormalVerb::RackPatchbayConnect,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('C'),
        NormalVerb::RackPatchbayEditCableAmount,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentZones),
        ch('a'),
        NormalVerb::RackAddZone,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailInstrumentZones),
        ch('d'),
        NormalVerb::RackDuplicateZone,
        false,
    ),
    // --- Take deck verbs ---
    bind(
        ScopeSet::Exact(NormalScope::Take),
        ch('v'),
        NormalVerb::TakeToggleVisualMark,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Take),
        ch('X'),
        NormalVerb::TakeDiscard,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Take),
        ch('o'),
        NormalVerb::TakeLoadFile,
        false,
    ),
    // --- Graph deck verbs (Signal & Composition) ---
    bind(
        ScopeSet::GraphAll,
        ch('v'),
        NormalVerb::GraphToggleMode,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('o'),
        NormalVerb::GraphRouteOutput,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('r'),
        NormalVerb::GraphRouteOutput,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('a'),
        NormalVerb::GraphOpenAddPicker,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('s'),
        NormalVerb::CreateSend,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('m'),
        NormalVerb::GraphAddModulation,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('d'),
        NormalVerb::CreateDuck,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('X'),
        NormalVerb::GraphUnlinkAll,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('d'),
        NormalVerb::CompAddTransform,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('r'),
        NormalVerb::CompEditNode,
        false,
    ),
    // --- Devices deck verbs (Audio & MIDI) ---
    bind(
        ScopeSet::DevicesAll,
        ch('H'),
        NormalVerb::DevicesPrevTab,
        true,
    ),
    bind(
        ScopeSet::DevicesAll,
        ch('L'),
        NormalVerb::DevicesNextTab,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesAudio),
        ch('r'),
        NormalVerb::AudioRescanDevices,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('a'),
        NormalVerb::MidiAddMapping,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('p'),
        NormalVerb::MidiCycleProfileNext,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('P'),
        NormalVerb::MidiCycleProfilePrev,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('r'),
        NormalVerb::MidiRescanPorts,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('v'),
        NormalVerb::MidiToggleMappingInvert,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('X'),
        NormalVerb::MidiClearUserMappings,
        false,
    ),
    // --- Macros deck verbs ---
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('1'),
        NormalVerb::MacroSelectSlot(0),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('2'),
        NormalVerb::MacroSelectSlot(1),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('3'),
        NormalVerb::MacroSelectSlot(2),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('4'),
        NormalVerb::MacroSelectSlot(3),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('5'),
        NormalVerb::MacroSelectSlot(4),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('6'),
        NormalVerb::MacroSelectSlot(5),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('7'),
        NormalVerb::MacroSelectSlot(6),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('8'),
        NormalVerb::MacroSelectSlot(7),
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('a'),
        NormalVerb::MacroAddBinding,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('r'),
        NormalVerb::MacroRename,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('v'),
        NormalVerb::MacroInvertBinding,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('X'),
        NormalVerb::MacroClear,
        false,
    ),
    // --- Bank deck verbs (Launchpad & Material library) ---
    bind(
        ScopeSet::BankAll,
        ch('v'),
        NormalVerb::BankToggleMode,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('a'),
        NormalVerb::BankAddLaunchOrLane,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('r'),
        NormalVerb::BankEditLaunchable,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('X'),
        NormalVerb::BankDropLaunchable,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('A'),
        NormalVerb::BankAuditionLaunch,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('m'),
        NormalVerb::ToggleLaneMute,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('s'),
        NormalVerb::ToggleLaneSolo,
        false,
    ),
    // --- Sample / Waveform deck verbs ---
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('H'),
        NormalVerb::SampleScrubCoarsePrev,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('L'),
        NormalVerb::SampleScrubCoarseNext,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('v'),
        NormalVerb::SampleToggleZeroSnap,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('X'),
        NormalVerb::SampleClearSlices,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('r'),
        NormalVerb::SampleRenameSlice,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('A'),
        NormalVerb::SampleAuditionSlice,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('B'),
        NormalVerb::SampleBrowseAssign,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('E'),
        NormalVerb::SampleOpenEditPicker,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('T'),
        NormalVerb::SampleTrim,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('N'),
        NormalVerb::SampleNormalize,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('K'),
        NormalVerb::SampleSliceToKit,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('W'),
        NormalVerb::SampleWriteRiffMetadata,
        false,
    ),
    // --- Detail::Lane verbs ---
    bind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('r'),
        NormalVerb::LaneReplaceOrRename,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('d'),
        NormalVerb::LaneAddTransform,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('b'),
        NormalVerb::ChainBypassOrJumpPrev,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('X'),
        NormalVerb::LaneDelete,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('A'),
        NormalVerb::AuditionLane,
        false,
    ),
    // --- Detail::Placement verbs ---
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('r'),
        NormalVerb::PlacementReplace,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('d'),
        NormalVerb::PlacementAddTransform,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('b'),
        NormalVerb::ChainBypassOrJumpPrev,
        true,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('v'),
        NormalVerb::PlacementVary,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('f'),
        NormalVerb::PlacementFork,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('o'),
        NormalVerb::PlacementOpenLocal,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('X'),
        NormalVerb::PlacementClearExceptions,
        false,
    ),
    bind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('A'),
        NormalVerb::PlacementAudition,
        false,
    ),
];

/// Resolve the single highest-specificity `Mode::Normal` binding for `(scope, code)`.
pub(crate) fn resolve_normal_binding(
    scope: NormalScope,
    code: KeyCode,
) -> Option<&'static NormalBinding> {
    let mut best: Option<&'static NormalBinding> = None;
    for binding in NORMAL_BINDINGS {
        if binding.key == code
            && binding.scope.matches(scope)
            && best.is_none_or(|prev| binding.scope.specificity() > prev.scope.specificity())
        {
            best = Some(binding);
        }
    }
    best
}

// ============================================================================
// Declarative `Mode::Edit` table (home-row zero-modifier sculpting)
// ============================================================================

/// Logical verb dispatched by a `Mode::Edit` keybinding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EditVerb {
    // Global controls active in Edit mode
    TogglePlay,
    UndoOrPopStaged,
    Redo,
    OpenContextMenu,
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

    // 1D Control decks (`h/l` adjust, `j/k` walk rows, `J/K` reorder)
    AdjustScalar { direction: i8, coarse: bool },
    StepRowNext,
    StepRowPrev,
    ReorderDown,
    ReorderUp,
    JumpGroupNext,
    JumpGroupPrev,

    // Mixer / Channel / Effect / Chain / Macros quick controls inside Edit
    ToggleMute,
    ToggleSolo,
    ToggleInsertBypass,
    ChannelBypassOrJumpPrev,
    ChainBypassOrJumpPrev,
    InvertMacroRange,
    MacroSelectSlot(u8),

    // Rack Patchbay inside Edit
    CycleCableNext,
    CycleCablePrev,
    PatchbayConnect,
    PatchbayCut,
    PatchbayPin,

    // Arrange Placements inside Edit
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

    // Pattern Notes sculpting inside Edit
    EditNotePitch { direction: i8, octave: bool },
    EditNoteGate { direction: i8, coarse: bool },
    EditNoteVelocity { direction: i8, coarse: bool },
    EditNoteProbability(i8),
    EditNoteRetrigger(i8),
    EditNoteOffset { direction: i8, grid: bool },
    EditAccidental(i8),
    CycleStepCondition(i8),
    StackChordVoice,
    AddSubStepEvent,
    SubdivideStep,
    StepNoteVoice(isize),
    ToggleNoteMute,
    DeleteSelectedVoice,
    ClearCurrentStep,
    SwitchToStepInsert,

    // Pattern Values sculpting inside Edit
    EditValue { direction: i8, coarse: bool },
    SlideValuePoint { direction: i8, coarse: bool },
    BeginValueMode,
    DeleteValuePoint,

    // Pattern Rhythm inside Edit
    StepPatternCursor(isize),
    ToggleRhythmHit,

    // Shared Pattern stepping inside Edit
    JumpEventNext,
    JumpEventPrev,
    JumpBarPrev,
    JumpBarNext,
    EditPatternDef,

    // Composition Graph inside Edit
    CompAddTransform,
    CompRemoveTransform,
    CompEditNode,

    // Sample deck inside Edit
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditBinding {
    pub scope: ScopeSet,
    pub key: KeyCode,
    pub verb: EditVerb,
    pub repeatable: bool,
}

const fn ebind(scope: ScopeSet, key: KeyCode, verb: EditVerb, repeatable: bool) -> EditBinding {
    EditBinding {
        scope,
        key,
        verb,
        repeatable,
    }
}

/// Authoritative `Mode::Edit` keymap table.
///
/// Entered via `e` on any editable deck and exited with `Esc`. Home-row `h/j/k/l` (`H/J/K/L`
/// coarse) sculpt directly with zero `Alt` modifiers while `Space` and `u/U` stay active.
pub(crate) const EDIT_BINDINGS: &[EditBinding] = &[
    // --- Global inside Edit ---
    ebind(ScopeSet::Global, ch(' '), EditVerb::TogglePlay, false),
    ebind(ScopeSet::Global, ch('u'), EditVerb::UndoOrPopStaged, true),
    ebind(ScopeSet::Global, ch('U'), EditVerb::Redo, true),
    ebind(ScopeSet::Global, ch(';'), EditVerb::OpenContextMenu, false),
    ebind(ScopeSet::Global, ch('@'), EditVerb::RepeatLast, false),
    ebind(ScopeSet::Global, ch('\''), EditVerb::ToggleFromHere, false),
    ebind(ScopeSet::Global, ch('A'), EditVerb::Audition, false),
    ebind(ScopeSet::Global, ch('M'), EditVerb::ToggleMidiLearn, false),
    ebind(ScopeSet::Global, ch('R'), EditVerb::ToggleMidiRecord, false),
    ebind(
        ScopeSet::Global,
        KeyCode::Tab,
        EditVerb::ExitAndCycleFocusNext,
        true,
    ),
    ebind(
        ScopeSet::Global,
        KeyCode::BackTab,
        EditVerb::ExitAndCycleFocusPrev,
        true,
    ),
    ebind(
        ScopeSet::Global,
        KeyCode::Enter,
        EditVerb::ExactOrActivate,
        false,
    ),
    ebind(
        ScopeSet::Global,
        KeyCode::Backspace,
        EditVerb::ResetFocused,
        false,
    ),
    // --- Zoomable timelines ---
    ebind(ScopeSet::Zoomable, ch('='), EditVerb::ZoomIn, true),
    ebind(ScopeSet::Zoomable, ch('+'), EditVerb::ZoomIn, true),
    ebind(ScopeSet::Zoomable, ch('-'), EditVerb::ZoomOut, true),
    // --- 1D Control decks (`h/l` adjust, `j/k` step row, `J/K` reorder) ---
    ebind(
        ScopeSet::ControlEdit,
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::ControlEdit,
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::ControlEdit,
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::ControlEdit,
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::ControlEdit,
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::ControlEdit,
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(ScopeSet::ControlEdit, ch('j'), EditVerb::StepRowNext, true),
    ebind(
        ScopeSet::ControlEdit,
        KeyCode::Down,
        EditVerb::StepRowNext,
        true,
    ),
    ebind(ScopeSet::ControlEdit, ch('k'), EditVerb::StepRowPrev, true),
    ebind(
        ScopeSet::ControlEdit,
        KeyCode::Up,
        EditVerb::StepRowPrev,
        true,
    ),
    ebind(ScopeSet::ControlEdit, ch('J'), EditVerb::ReorderDown, false),
    ebind(ScopeSet::ControlEdit, ch('K'), EditVerb::ReorderUp, false),
    ebind(
        ScopeSet::ControlEdit,
        ch('w'),
        EditVerb::JumpGroupNext,
        true,
    ),
    ebind(
        ScopeSet::ControlEdit,
        ch('b'),
        EditVerb::JumpGroupPrev,
        true,
    ),
    // Mixer / Channel / Effect / Macros specifics inside Edit
    ebind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('s'),
        EditVerb::ToggleSolo,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('b'),
        EditVerb::ToggleInsertBypass,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('s'),
        EditVerb::ToggleSolo,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('b'),
        EditVerb::ChannelBypassOrJumpPrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('b'),
        EditVerb::ChainBypassOrJumpPrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('b'),
        EditVerb::ChainBypassOrJumpPrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('v'),
        EditVerb::InvertMacroRange,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('1'),
        EditVerb::MacroSelectSlot(0),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('2'),
        EditVerb::MacroSelectSlot(1),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('3'),
        EditVerb::MacroSelectSlot(2),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('4'),
        EditVerb::MacroSelectSlot(3),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('5'),
        EditVerb::MacroSelectSlot(4),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('6'),
        EditVerb::MacroSelectSlot(5),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('7'),
        EditVerb::MacroSelectSlot(6),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('8'),
        EditVerb::MacroSelectSlot(7),
        false,
    ),
    // Sample deck specifics inside Edit
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('['),
        EditVerb::SampleCropStart,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch(']'),
        EditVerb::SampleCropEnd,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('{'),
        EditVerb::SampleLoopStart,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('}'),
        EditVerb::SampleLoopEnd,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('m'),
        EditVerb::SampleCycleLoopMode,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('v'),
        EditVerb::SampleToggleSnap,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('s'),
        EditVerb::SampleSplit,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('x'),
        EditVerb::SampleDeleteSlice,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('X'),
        EditVerb::SampleClearSlices,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('d'),
        EditVerb::SampleAutoSlice,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('D'),
        EditVerb::SampleGridSlice,
        false,
    ),
    // --- Rack Patchbay inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('j'),
        EditVerb::CycleCableNext,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Down,
        EditVerb::CycleCableNext,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('w'),
        EditVerb::CycleCableNext,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('k'),
        EditVerb::CycleCablePrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Up,
        EditVerb::CycleCablePrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('b'),
        EditVerb::CycleCablePrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('c'),
        EditVerb::PatchbayConnect,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('x'),
        EditVerb::PatchbayCut,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('p'),
        EditVerb::PatchbayPin,
        false,
    ),
    // --- Arrange Placements inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('h'),
        EditVerb::MovePlacementHoriz {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Left,
        EditVerb::MovePlacementHoriz {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('l'),
        EditVerb::MovePlacementHoriz {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Right,
        EditVerb::MovePlacementHoriz {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('H'),
        EditVerb::MovePlacementHoriz {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('L'),
        EditVerb::MovePlacementHoriz {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('j'),
        EditVerb::MovePlacementLaneOrReorder(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Down,
        EditVerb::MovePlacementLaneOrReorder(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('k'),
        EditVerb::MovePlacementLaneOrReorder(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Up,
        EditVerb::MovePlacementLaneOrReorder(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch(','),
        EditVerb::ResizePlacement {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('.'),
        EditVerb::ResizePlacement {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('<'),
        EditVerb::ResizePlacement {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('>'),
        EditVerb::ResizePlacement {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('d'),
        EditVerb::DuplicatePlacement,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('x'),
        EditVerb::DeletePlacement,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('r'),
        EditVerb::EditArrangeTarget,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('o'),
        EditVerb::TogglePlacementScope,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('s'),
        EditVerb::SilenceLaneAtCursor,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('c'),
        EditVerb::CaptureIntoSection,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('D'),
        EditVerb::DetachSectionAtCursor,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('w'),
        EditVerb::WrapPlacementChain,
        false,
    ),
    // --- Pattern Notes sculpting inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('j'),
        EditVerb::EditNotePitch {
            direction: -1,
            octave: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Down,
        EditVerb::EditNotePitch {
            direction: -1,
            octave: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('k'),
        EditVerb::EditNotePitch {
            direction: 1,
            octave: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Up,
        EditVerb::EditNotePitch {
            direction: 1,
            octave: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('J'),
        EditVerb::EditNotePitch {
            direction: -1,
            octave: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('K'),
        EditVerb::EditNotePitch {
            direction: 1,
            octave: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('h'),
        EditVerb::EditNoteGate {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Left,
        EditVerb::EditNoteGate {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('l'),
        EditVerb::EditNoteGate {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Right,
        EditVerb::EditNoteGate {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('H'),
        EditVerb::EditNoteGate {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('L'),
        EditVerb::EditNoteGate {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch(','),
        EditVerb::EditNoteVelocity {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('.'),
        EditVerb::EditNoteVelocity {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('<'),
        EditVerb::EditNoteVelocity {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('>'),
        EditVerb::EditNoteVelocity {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('['),
        EditVerb::EditAccidental(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch(']'),
        EditVerb::EditAccidental(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('#'),
        EditVerb::EditAccidental(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('c'),
        EditVerb::CycleStepCondition(1),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('C'),
        EditVerb::CycleStepCondition(-1),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('p'),
        EditVerb::EditNoteProbability(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('P'),
        EditVerb::EditNoteProbability(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('t'),
        EditVerb::EditNoteRetrigger(1),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('T'),
        EditVerb::EditNoteRetrigger(-1),
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('o'),
        EditVerb::StackChordVoice,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('O'),
        EditVerb::AddSubStepEvent,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('s'),
        EditVerb::SubdivideStep,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('('),
        EditVerb::EditNoteOffset {
            direction: -1,
            grid: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch(')'),
        EditVerb::EditNoteOffset {
            direction: 1,
            grid: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('n'),
        EditVerb::EditNoteOffset {
            direction: 1,
            grid: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('N'),
        EditVerb::EditNoteOffset {
            direction: -1,
            grid: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('v'),
        EditVerb::StepNoteVoice(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('V'),
        EditVerb::StepNoteVoice(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('m'),
        EditVerb::ToggleNoteMute,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('x'),
        EditVerb::DeleteSelectedVoice,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('X'),
        EditVerb::ClearCurrentStep,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('i'),
        EditVerb::SwitchToStepInsert,
        false,
    ),
    // --- Pattern Values sculpting inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('j'),
        EditVerb::EditValue {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Down,
        EditVerb::EditValue {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('k'),
        EditVerb::EditValue {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Up,
        EditVerb::EditValue {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('J'),
        EditVerb::EditValue {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('K'),
        EditVerb::EditValue {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('h'),
        EditVerb::SlideValuePoint {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Left,
        EditVerb::SlideValuePoint {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('l'),
        EditVerb::SlideValuePoint {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Right,
        EditVerb::SlideValuePoint {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('H'),
        EditVerb::SlideValuePoint {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('L'),
        EditVerb::SlideValuePoint {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch(','),
        EditVerb::EditValue {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('.'),
        EditVerb::EditValue {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('<'),
        EditVerb::EditValue {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('>'),
        EditVerb::EditValue {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('m'),
        EditVerb::BeginValueMode,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('x'),
        EditVerb::DeleteValuePoint,
        false,
    ),
    // --- Pattern Rhythm inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('h'),
        EditVerb::StepPatternCursor(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Left,
        EditVerb::StepPatternCursor(-1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('l'),
        EditVerb::StepPatternCursor(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Right,
        EditVerb::StepPatternCursor(1),
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('j'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Down,
        EditVerb::ToggleRhythmHit,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('k'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Up,
        EditVerb::ToggleRhythmHit,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('m'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('x'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    // --- Derived / Generator Pattern parameter sculpting inside Edit ---
    ebind(
        ScopeSet::PatternParamEdit,
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::PatternParamEdit,
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::PatternParamEdit,
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::PatternParamEdit,
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::PatternParamEdit,
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::PatternParamEdit,
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::PatternParamEdit,
        ch('r'),
        EditVerb::EditPatternDef,
        false,
    ),
    // Shared Pattern bar/event stepping inside Edit
    ebind(ScopeSet::PatternAll, ch('w'), EditVerb::JumpEventNext, true),
    ebind(ScopeSet::PatternAll, ch('b'), EditVerb::JumpEventPrev, true),
    ebind(ScopeSet::PatternAll, ch('{'), EditVerb::JumpBarPrev, true),
    ebind(ScopeSet::PatternAll, ch('}'), EditVerb::JumpBarNext, true),
    // --- Composition Graph inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('j'),
        EditVerb::StepRowNext,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Down,
        EditVerb::StepRowNext,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('k'),
        EditVerb::StepRowPrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Up,
        EditVerb::StepRowPrev,
        true,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('d'),
        EditVerb::CompAddTransform,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('x'),
        EditVerb::CompRemoveTransform,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('r'),
        EditVerb::CompEditNode,
        false,
    ),
    // --- Bank Launch lane reordering inside Edit ---
    ebind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('j'),
        EditVerb::ReorderDown,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        KeyCode::Down,
        EditVerb::ReorderDown,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('J'),
        EditVerb::ReorderDown,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('k'),
        EditVerb::ReorderUp,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        KeyCode::Up,
        EditVerb::ReorderUp,
        false,
    ),
    ebind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('K'),
        EditVerb::ReorderUp,
        false,
    ),
];

/// Resolve the single highest-specificity `Mode::Edit` binding for `(scope, code)`.
pub(crate) fn resolve_edit_binding(
    scope: NormalScope,
    code: KeyCode,
) -> Option<&'static EditBinding> {
    let mut best: Option<&'static EditBinding> = None;
    for binding in EDIT_BINDINGS {
        if binding.key == code
            && binding.scope.matches(scope)
            && best.is_none_or(|prev| binding.scope.specificity() > prev.scope.specificity())
        {
            best = Some(binding);
        }
    }
    best
}

// ============================================================================
// Declarative global `Ctrl` / `Ctrl+Shift` chord table
// ============================================================================

/// Modifier requirement for a `Ctrl`-prefixed global chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChordMod {
    /// Unshifted `Ctrl+<key>`.
    Ctrl,
    /// Shifted `Ctrl+Shift+<key>` (including shifted punctuation such as `Ctrl+?`, `Ctrl+<`).
    CtrlShift,
    /// Matches either `Ctrl+<key>` or `Ctrl+Shift+<key>` (e.g. `Ctrl+=`/`Ctrl++`, `Ctrl+,`).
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

/// Active mode context for resolving global `Ctrl` / `Ctrl+Shift` chords.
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

/// Context set a [`ChordBinding`] applies to.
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

/// Logical verb dispatched by a global `Ctrl` / `Ctrl+Shift` chord.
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct ChordBinding {
    pub modifier: ChordMod,
    pub scope: ChordScope,
    pub key: KeyCode,
    pub verb: ChordVerb,
    pub repeatable: bool,
}

const fn cbind(
    modifier: ChordMod,
    scope: ChordScope,
    key: KeyCode,
    verb: ChordVerb,
    repeatable: bool,
) -> ChordBinding {
    ChordBinding {
        modifier,
        scope,
        key,
        verb,
        repeatable,
    }
}

/// Authoritative global `Ctrl` and `Ctrl+Shift` chord table.
///
/// Unshifted `Ctrl+<deck>` chords focus all 10 docked workspace decks + core CUA verbs;
/// shifted `Ctrl+Shift+<key>` chords open overlays/modals and CUA Redo.
pub(crate) const CHORD_BINDINGS: &[ChordBinding] = &[
    // Universal cancellation & Jam toggle
    cbind(
        ChordMod::Ctrl,
        ChordScope::Any,
        ch('c'),
        ChordVerb::CancelOrQuit,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceJamOrPreview,
        ch('j'),
        ChordVerb::ToggleJam,
        false,
    ),
    // Zoom chords (`Normal`, `Edit`, `Insert`)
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
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrInsert,
        ch('-'),
        ChordVerb::ZoomOut,
        true,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrInsert,
        ch('0'),
        ChordVerb::ZoomReset,
        false,
    ),
    // `Ctrl+Shift+<key>` modals, overlays & CUA Redo
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceOrJam,
        ch('p'),
        ChordVerb::OpenPalette,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::WorkspaceJamOrHelp,
        ch('/'),
        ChordVerb::ToggleHelp,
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
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('f'),
        ChordVerb::OpenFileHubQuick,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('o'),
        ChordVerb::OpenFileHubQuick,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('s'),
        ChordVerb::OpenSaveAs,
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
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('i'),
        ChordVerb::OpenSongProperties,
        false,
    ),
    cbind(
        ChordMod::CtrlAny,
        ChordScope::Workspace,
        ch(','),
        ChordVerb::OpenSettings,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('b'),
        ChordVerb::BrowseSamples,
        false,
    ),
    cbind(
        ChordMod::CtrlShift,
        ChordScope::Workspace,
        ch('n'),
        ChordVerb::BeginCreate,
        false,
    ),
    // Unshifted `Ctrl+<key>` CUA core & 10 docked workspace decks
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
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('z'),
        ChordVerb::Undo,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::WorkspaceOrSongProperties,
        ch('r'),
        ChordVerb::Redo,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('w'),
        ChordVerb::EnterWindowPrefix,
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('a'),
        ChordVerb::FocusDeck(DeckKind::Arrange),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('p'),
        ChordVerb::FocusDeck(DeckKind::Pattern),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('b'),
        ChordVerb::FocusDeck(DeckKind::Bank),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('m'),
        ChordVerb::FocusDeck(DeckKind::Mixer),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('i'),
        ChordVerb::FocusDeck(DeckKind::Instrument),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('k'),
        ChordVerb::FocusDeck(DeckKind::Macros),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('t'),
        ChordVerb::FocusDeck(DeckKind::Take),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('g'),
        ChordVerb::FocusDeck(DeckKind::Graph),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('d'),
        ChordVerb::FocusDeck(DeckKind::Midi),
        false,
    ),
    cbind(
        ChordMod::Ctrl,
        ChordScope::Workspace,
        ch('o'),
        ChordVerb::FocusDeck(DeckKind::Output),
        false,
    ),
];

/// Normalize a `Ctrl`-modified [`KeyEvent`] into `(lowercase_base_key, shifted)`.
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

/// Resolve a `Ctrl` / `Ctrl+Shift` chord for `(ctx, key)`.
pub(crate) fn resolve_chord_binding(
    ctx: ChordContext,
    key: KeyEvent,
) -> Option<&'static ChordBinding> {
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    let (norm, shifted) = normalize_chord_key(key);
    CHORD_BINDINGS
        .iter()
        .find(|b| b.key == norm && b.modifier.matches(shifted) && b.scope.matches(ctx))
}

// ============================================================================
// Declarative modal overlay tables (`Help`, `Settings`, `SongProperties`,
// `Confirm`, `Inspect`/`Assets`, `Tutorial`, `FileHub` Save/Export)
// ============================================================================

/// Active browse vs value-edit sub-mode for overlays supporting `e` edit mode
/// (`Settings`, `SongProperties`, `FileHub` Export).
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
    pub(crate) const fn specificity(self) -> u8 {
        match self {
            Self::Exact(_) => 2,
            Self::Both => 1,
        }
    }

    pub(crate) const fn matches(self, mode: OverlaySubMode) -> bool {
        match self {
            Self::Both => true,
            Self::Exact(target) => mode as u8 == target as u8,
        }
    }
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct HelpBinding {
    pub key: KeyCode,
    pub verb: HelpVerb,
    pub repeatable: bool,
}

const fn hbind(key: KeyCode, verb: HelpVerb, repeatable: bool) -> HelpBinding {
    HelpBinding {
        key,
        verb,
        repeatable,
    }
}

pub(crate) const HELP_BINDINGS: &[HelpBinding] = &[
    hbind(ch('?'), HelpVerb::Close, false),
    hbind(ch('/'), HelpVerb::StartSearch, false),
    hbind(ch('h'), HelpVerb::PrevTab, true),
    hbind(ch('H'), HelpVerb::PrevTab, true),
    hbind(KeyCode::Left, HelpVerb::PrevTab, true),
    hbind(KeyCode::BackTab, HelpVerb::PrevTab, true),
    hbind(ch('l'), HelpVerb::NextTab, true),
    hbind(ch('L'), HelpVerb::NextTab, true),
    hbind(KeyCode::Right, HelpVerb::NextTab, true),
    hbind(KeyCode::Tab, HelpVerb::NextTab, true),
    hbind(ch(' '), HelpVerb::TogglePlay, false),
    hbind(ch('j'), HelpVerb::ScrollDown, true),
    hbind(KeyCode::Down, HelpVerb::ScrollDown, true),
    hbind(ch('k'), HelpVerb::ScrollUp, true),
    hbind(KeyCode::Up, HelpVerb::ScrollUp, true),
    hbind(ch('0'), HelpVerb::ScrollTop, true),
    hbind(ch('$'), HelpVerb::ScrollBottom, true),
    hbind(ch('G'), HelpVerb::ScrollBottom, true),
    hbind(KeyCode::End, HelpVerb::ScrollBottom, true),
    hbind(KeyCode::PageUp, HelpVerb::PageUp, true),
    hbind(KeyCode::PageDown, HelpVerb::PageDown, true),
];

pub(crate) fn resolve_help_binding(code: KeyCode) -> Option<&'static HelpBinding> {
    HELP_BINDINGS.iter().find(|b| b.key == code)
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct SettingsBinding {
    pub mode: OverlayModeSet,
    pub key: KeyCode,
    pub verb: SettingsVerb,
    pub repeatable: bool,
}

const fn sbind(
    mode: OverlayModeSet,
    key: KeyCode,
    verb: SettingsVerb,
    repeatable: bool,
) -> SettingsBinding {
    SettingsBinding {
        mode,
        key,
        verb,
        repeatable,
    }
}

pub(crate) const SETTINGS_BINDINGS: &[SettingsBinding] = &[
    // Shared across Browse and Edit sub-modes
    sbind(OverlayModeSet::Both, ch('j'), SettingsVerb::NextRow, true),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        SettingsVerb::NextRow,
        true,
    ),
    sbind(OverlayModeSet::Both, ch('k'), SettingsVerb::PrevRow, true),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        SettingsVerb::PrevRow,
        true,
    ),
    sbind(OverlayModeSet::Both, ch('w'), SettingsVerb::NextGroup, true),
    sbind(OverlayModeSet::Both, ch('b'), SettingsVerb::PrevGroup, true),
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
    // Browse sub-mode (bare h/l strictly unbound)
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('e'),
        SettingsVerb::EnterEdit,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('0'),
        SettingsVerb::FirstRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('$'),
        SettingsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('G'),
        SettingsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::End,
        SettingsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::PageUp,
        SettingsVerb::PageUp,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::PageDown,
        SettingsVerb::PageDown,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('a'),
        SettingsVerb::AddDir,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('x'),
        SettingsVerb::RemoveDir,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::Backspace,
        SettingsVerb::RemoveDir,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('F'),
        SettingsVerb::PickFolderDialog,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('r'),
        SettingsVerb::ResetConfig,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('s'),
        SettingsVerb::SaveConfig,
        false,
    ),
    // Edit sub-mode (`e`): home-row `h/l` (`H/L` coarse) adjusts core settings, `Bksp` resets
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('h'),
        SettingsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Left,
        SettingsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('l'),
        SettingsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Right,
        SettingsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('H'),
        SettingsVerb::Adjust {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('L'),
        SettingsVerb::Adjust {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Backspace,
        SettingsVerb::ResetRow,
        false,
    ),
];

pub(crate) fn resolve_settings_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static SettingsBinding> {
    let mut best: Option<&'static SettingsBinding> = None;
    for b in SETTINGS_BINDINGS {
        if b.key == code
            && b.mode.matches(mode)
            && best.is_none_or(|prev| b.mode.specificity() > prev.mode.specificity())
        {
            best = Some(b);
        }
    }
    best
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct SongPropsBinding {
    pub mode: OverlayModeSet,
    pub key: KeyCode,
    pub verb: SongPropsVerb,
    pub repeatable: bool,
}

const fn spbind(
    mode: OverlayModeSet,
    key: KeyCode,
    verb: SongPropsVerb,
    repeatable: bool,
) -> SongPropsBinding {
    SongPropsBinding {
        mode,
        key,
        verb,
        repeatable,
    }
}

pub(crate) const SONG_PROPS_BINDINGS: &[SongPropsBinding] = &[
    // Shared across Browse and Edit sub-modes
    spbind(OverlayModeSet::Both, ch('u'), SongPropsVerb::Undo, false),
    spbind(OverlayModeSet::Both, ch('U'), SongPropsVerb::Redo, false),
    spbind(OverlayModeSet::Both, ch('j'), SongPropsVerb::NextRow, true),
    spbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        SongPropsVerb::NextRow,
        true,
    ),
    spbind(OverlayModeSet::Both, ch('k'), SongPropsVerb::PrevRow, true),
    spbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        SongPropsVerb::PrevRow,
        true,
    ),
    spbind(
        OverlayModeSet::Both,
        ch('w'),
        SongPropsVerb::NextGroup,
        true,
    ),
    spbind(
        OverlayModeSet::Both,
        ch('b'),
        SongPropsVerb::PrevGroup,
        true,
    ),
    spbind(
        OverlayModeSet::Both,
        ch('c'),
        SongPropsVerb::PickCycleBoundary,
        false,
    ),
    spbind(
        OverlayModeSet::Both,
        KeyCode::Enter,
        SongPropsVerb::ActivateRow,
        false,
    ),
    // Browse sub-mode (bare h/l strictly unbound)
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('e'),
        SongPropsVerb::EnterEdit,
        false,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('0'),
        SongPropsVerb::FirstRow,
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('$'),
        SongPropsVerb::LastRow,
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('G'),
        SongPropsVerb::LastRow,
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::End,
        SongPropsVerb::LastRow,
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::PageUp,
        SongPropsVerb::PageUp,
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::PageDown,
        SongPropsVerb::PageDown,
        true,
    ),
    // Edit sub-mode (`e`)
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('h'),
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Left,
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('l'),
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Right,
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('H'),
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('L'),
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    spbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Backspace,
        SongPropsVerb::ResetRow,
        false,
    ),
];

pub(crate) fn resolve_song_props_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static SongPropsBinding> {
    let mut best: Option<&'static SongPropsBinding> = None;
    for b in SONG_PROPS_BINDINGS {
        if b.key == code
            && b.mode.matches(mode)
            && best.is_none_or(|prev| b.mode.specificity() > prev.mode.specificity())
        {
            best = Some(b);
        }
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ConfirmVerb {
    SaveAndQuit,
    Confirm,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ConfirmBinding {
    pub key: KeyCode,
    pub verb: ConfirmVerb,
    pub repeatable: bool,
}

pub(crate) const CONFIRM_BINDINGS: &[ConfirmBinding] = &[
    ConfirmBinding {
        key: ch('s'),
        verb: ConfirmVerb::SaveAndQuit,
        repeatable: false,
    },
    ConfirmBinding {
        key: ch('y'),
        verb: ConfirmVerb::Confirm,
        repeatable: false,
    },
    ConfirmBinding {
        key: KeyCode::Enter,
        verb: ConfirmVerb::Confirm,
        repeatable: false,
    },
];

pub(crate) fn resolve_confirm_binding(code: KeyCode) -> Option<&'static ConfirmBinding> {
    CONFIRM_BINDINGS.iter().find(|b| b.key == code)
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct InspectBinding {
    pub key: KeyCode,
    pub verb: InspectVerb,
    pub repeatable: bool,
}

pub(crate) const INSPECT_BINDINGS: &[InspectBinding] = &[
    InspectBinding {
        key: ch('r'),
        verb: InspectVerb::ReloadSamples,
        repeatable: false,
    },
    InspectBinding {
        key: ch('j'),
        verb: InspectVerb::ScrollDown,
        repeatable: true,
    },
    InspectBinding {
        key: KeyCode::Down,
        verb: InspectVerb::ScrollDown,
        repeatable: true,
    },
    InspectBinding {
        key: ch('k'),
        verb: InspectVerb::ScrollUp,
        repeatable: true,
    },
    InspectBinding {
        key: KeyCode::Up,
        verb: InspectVerb::ScrollUp,
        repeatable: true,
    },
    InspectBinding {
        key: ch('0'),
        verb: InspectVerb::ScrollTop,
        repeatable: true,
    },
    InspectBinding {
        key: ch('$'),
        verb: InspectVerb::ScrollBottom,
        repeatable: true,
    },
    InspectBinding {
        key: ch('G'),
        verb: InspectVerb::ScrollBottom,
        repeatable: true,
    },
    InspectBinding {
        key: KeyCode::End,
        verb: InspectVerb::ScrollBottom,
        repeatable: true,
    },
    InspectBinding {
        key: KeyCode::PageUp,
        verb: InspectVerb::PageUp,
        repeatable: true,
    },
    InspectBinding {
        key: KeyCode::PageDown,
        verb: InspectVerb::PageDown,
        repeatable: true,
    },
];

pub(crate) fn resolve_inspect_binding(code: KeyCode) -> Option<&'static InspectBinding> {
    INSPECT_BINDINGS.iter().find(|b| b.key == code)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TutorialVerb {
    NextLesson,
    PrevLesson,
    TryCommand,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TutorialBinding {
    pub key: KeyCode,
    pub verb: TutorialVerb,
    pub repeatable: bool,
}

pub(crate) const TUTORIAL_BINDINGS: &[TutorialBinding] = &[
    TutorialBinding {
        key: ch('j'),
        verb: TutorialVerb::NextLesson,
        repeatable: true,
    },
    TutorialBinding {
        key: KeyCode::Down,
        verb: TutorialVerb::NextLesson,
        repeatable: true,
    },
    TutorialBinding {
        key: ch('k'),
        verb: TutorialVerb::PrevLesson,
        repeatable: true,
    },
    TutorialBinding {
        key: KeyCode::Up,
        verb: TutorialVerb::PrevLesson,
        repeatable: true,
    },
    TutorialBinding {
        key: KeyCode::Enter,
        verb: TutorialVerb::TryCommand,
        repeatable: false,
    },
];

pub(crate) fn resolve_tutorial_binding(code: KeyCode) -> Option<&'static TutorialBinding> {
    TUTORIAL_BINDINGS.iter().find(|b| b.key == code)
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct FileHubSaveBinding {
    pub key: KeyCode,
    pub verb: FileHubSaveVerb,
    pub repeatable: bool,
}

pub(crate) const FILE_HUB_SAVE_BINDINGS: &[FileHubSaveBinding] = &[
    FileHubSaveBinding {
        key: ch('h'),
        verb: FileHubSaveVerb::PrevTab,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: KeyCode::Left,
        verb: FileHubSaveVerb::PrevTab,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: ch('l'),
        verb: FileHubSaveVerb::NextTab,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: KeyCode::Right,
        verb: FileHubSaveVerb::NextTab,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: ch('j'),
        verb: FileHubSaveVerb::NextRow,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: KeyCode::Down,
        verb: FileHubSaveVerb::NextRow,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: ch('k'),
        verb: FileHubSaveVerb::PrevRow,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: KeyCode::Up,
        verb: FileHubSaveVerb::PrevRow,
        repeatable: true,
    },
    FileHubSaveBinding {
        key: ch('e'),
        verb: FileHubSaveVerb::EditPath,
        repeatable: false,
    },
    FileHubSaveBinding {
        key: KeyCode::Enter,
        verb: FileHubSaveVerb::RunRow,
        repeatable: false,
    },
];

pub(crate) fn resolve_file_hub_save_binding(code: KeyCode) -> Option<&'static FileHubSaveBinding> {
    FILE_HUB_SAVE_BINDINGS.iter().find(|b| b.key == code)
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct FileHubExportBinding {
    pub mode: OverlayModeSet,
    pub key: KeyCode,
    pub verb: FileHubExportVerb,
    pub repeatable: bool,
}

const fn fhebind(
    mode: OverlayModeSet,
    key: KeyCode,
    verb: FileHubExportVerb,
    repeatable: bool,
) -> FileHubExportBinding {
    FileHubExportBinding {
        mode,
        key,
        verb,
        repeatable,
    }
}

pub(crate) const FILE_HUB_EXPORT_BINDINGS: &[FileHubExportBinding] = &[
    fhebind(
        OverlayModeSet::Both,
        ch('j'),
        FileHubExportVerb::NextRow,
        true,
    ),
    fhebind(
        OverlayModeSet::Both,
        KeyCode::Down,
        FileHubExportVerb::NextRow,
        true,
    ),
    fhebind(
        OverlayModeSet::Both,
        ch('k'),
        FileHubExportVerb::PrevRow,
        true,
    ),
    fhebind(
        OverlayModeSet::Both,
        KeyCode::Up,
        FileHubExportVerb::PrevRow,
        true,
    ),
    fhebind(
        OverlayModeSet::Both,
        KeyCode::Enter,
        FileHubExportVerb::ActivateOrRender,
        false,
    ),
    // Browse sub-mode
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('h'),
        FileHubExportVerb::PrevTab,
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::Left,
        FileHubExportVerb::PrevTab,
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('l'),
        FileHubExportVerb::NextTab,
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::Right,
        FileHubExportVerb::NextTab,
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('e'),
        FileHubExportVerb::EnterEditOrPath,
        false,
    ),
    // Edit sub-mode (`e`)
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('h'),
        FileHubExportVerb::AdjustOption(-1),
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Left,
        FileHubExportVerb::AdjustOption(-1),
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('l'),
        FileHubExportVerb::AdjustOption(1),
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Right,
        FileHubExportVerb::AdjustOption(1),
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('+'),
        FileHubExportVerb::AdjustCustomBars(4),
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('='),
        FileHubExportVerb::AdjustCustomBars(4),
        true,
    ),
    fhebind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('-'),
        FileHubExportVerb::AdjustCustomBars(-4),
        true,
    ),
];

pub(crate) fn resolve_file_hub_export_binding(
    mode: OverlaySubMode,
    code: KeyCode,
) -> Option<&'static FileHubExportBinding> {
    let mut best: Option<&'static FileHubExportBinding> = None;
    for b in FILE_HUB_EXPORT_BINDINGS {
        if b.key == code
            && b.mode.matches(mode)
            && best.is_none_or(|prev| b.mode.specificity() > prev.mode.specificity())
        {
            best = Some(b);
        }
    }
    best
}

// ============================================================================
// Declarative prefix menu tables (`Go`, `Transport`, `Window`, `ArrangeViews`)
// Single point of truth shared by prefix dispatch and `App::hints()`.
// ============================================================================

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

#[derive(Clone, Copy, Debug)]
pub(crate) struct GoBinding {
    pub key: KeyCode,
    pub verb: GoVerb,
    pub hint: Option<(&'static str, &'static str)>,
}

pub(crate) const GO_PREFIX_BINDINGS: &[GoBinding] = &[
    GoBinding {
        key: ch('a'),
        verb: GoVerb::Deck(DeckKind::Arrange),
        hint: Some(("a", "Arrange")),
    },
    GoBinding {
        key: ch('b'),
        verb: GoVerb::Deck(DeckKind::Bank),
        hint: Some(("b", "Bank")),
    },
    GoBinding {
        key: ch('p'),
        verb: GoVerb::Deck(DeckKind::Pattern),
        hint: Some(("p", "Pattern")),
    },
    GoBinding {
        key: ch('w'),
        verb: GoVerb::Deck(DeckKind::Sample),
        hint: Some(("w", "Sample/Wave")),
    },
    GoBinding {
        key: ch('m'),
        verb: GoVerb::Deck(DeckKind::Mixer),
        hint: Some(("m", "Mixer")),
    },
    GoBinding {
        key: ch('t'),
        verb: GoVerb::Deck(DeckKind::Take),
        hint: Some(("t", "Take")),
    },
    GoBinding {
        key: ch('G'),
        verb: GoVerb::Deck(DeckKind::Graph),
        hint: Some(("G", "Graph")),
    },
    GoBinding {
        key: ch('d'),
        verb: GoVerb::Deck(DeckKind::Midi),
        hint: Some(("d", "Devices")),
    },
    GoBinding {
        key: ch('k'),
        verb: GoVerb::Deck(DeckKind::Macros),
        hint: Some(("k", "Macros")),
    },
    GoBinding {
        key: ch('f'),
        verb: GoVerb::FileHub,
        hint: Some(("f", "Files")),
    },
    GoBinding {
        key: ch('l'),
        verb: GoVerb::LinksMenu,
        hint: Some(("l", "Links")),
    },
    GoBinding {
        key: ch('i'),
        verb: GoVerb::Deck(DeckKind::Instrument),
        hint: Some(("i", "Instrument")),
    },
    GoBinding {
        key: ch('j'),
        verb: GoVerb::EnterJam,
        hint: Some(("j", "Jam")),
    },
    GoBinding {
        key: ch('s'),
        verb: GoVerb::FollowSource,
        hint: Some(("s/S", "Source/Samples")),
    },
    GoBinding {
        key: ch('S'),
        verb: GoVerb::BrowseSamples,
        hint: None,
    },
    GoBinding {
        key: ch('o'),
        verb: GoVerb::Deck(DeckKind::Output),
        hint: Some(("o", "Output")),
    },
    GoBinding {
        key: ch('P'),
        verb: GoVerb::SongProperties,
        hint: Some(("P", "Song Props")),
    },
    GoBinding {
        key: ch(','),
        verb: GoVerb::Settings,
        hint: Some((",", "Settings")),
    },
    GoBinding {
        key: ch('g'),
        verb: GoVerb::EdgeStart,
        hint: None,
    },
    GoBinding {
        key: ch('e'),
        verb: GoVerb::EdgeEnd,
        hint: None,
    },
];

pub(crate) fn resolve_go_prefix(code: KeyCode) -> Option<GoVerb> {
    GO_PREFIX_BINDINGS
        .iter()
        .find(|b| b.key == code)
        .map(|b| b.verb)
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct TransportBinding {
    pub key: KeyCode,
    pub verb: TransportVerb,
    pub hint: Option<(&'static str, &'static str)>,
}

pub(crate) const TRANSPORT_PREFIX_BINDINGS: &[TransportBinding] = &[
    TransportBinding {
        key: ch('f'),
        verb: TransportVerb::ToggleFollow,
        hint: Some(("f", "follow")),
    },
    TransportBinding {
        key: ch('g'),
        verb: TransportVerb::CueBar,
        hint: Some(("g", "cue bar")),
    },
    TransportBinding {
        key: ch('l'),
        verb: TransportVerb::LoopSection,
        hint: Some(("l", "loop section")),
    },
    TransportBinding {
        key: ch('x'),
        verb: TransportVerb::ClearLoop,
        hint: Some(("x", "clear loop")),
    },
    TransportBinding {
        key: ch('X'),
        verb: TransportVerb::CancelAllPending,
        hint: Some(("X", "cancel all")),
    },
    TransportBinding {
        key: ch('q'),
        verb: TransportVerb::CycleLaunchBoundary,
        hint: Some(("q/Q", "quantize/cycle")),
    },
    TransportBinding {
        key: ch('Q'),
        verb: TransportVerb::OpenCyclePicker,
        hint: None,
    },
    TransportBinding {
        key: ch('E'),
        verb: TransportVerb::ToggleEditTiming,
        hint: Some(("E", "edit timing")),
    },
    TransportBinding {
        key: ch('e'),
        verb: TransportVerb::CycleEndRule,
        hint: Some(("e", "end rule")),
    },
    TransportBinding {
        key: ch('s'),
        verb: TransportVerb::Stop,
        hint: Some(("s", "stop")),
    },
    TransportBinding {
        key: ch('r'),
        verb: TransportVerb::ToggleTakeArmed,
        hint: Some(("r", "arm take")),
    },
    TransportBinding {
        key: ch('R'),
        verb: TransportVerb::RestartLoop,
        hint: Some(("R", "restart loop")),
    },
    TransportBinding {
        key: ch('a'),
        verb: TransportVerb::ToggleAudioRecord,
        hint: Some(("a/A", "rec audio/dialog")),
    },
    TransportBinding {
        key: ch('A'),
        verb: TransportVerb::OpenRecordDialog,
        hint: None,
    },
    TransportBinding {
        key: ch('i'),
        verb: TransportVerb::CycleInputMonitor,
        hint: Some(("i", "input monitor")),
    },
    TransportBinding {
        key: ch('c'),
        verb: TransportVerb::CueCursor,
        hint: Some(("c/p", "cue/play cursor")),
    },
    TransportBinding {
        key: ch('p'),
        verb: TransportVerb::PlayCursor,
        hint: None,
    },
    TransportBinding {
        key: ch('C'),
        verb: TransportVerb::ClearMeters,
        hint: Some(("C", "clear clips")),
    },
    TransportBinding {
        key: ch('b'),
        verb: TransportVerb::OpenBounceDialog,
        hint: Some(("b", "bounce")),
    },
];

pub(crate) fn resolve_transport_prefix(code: KeyCode) -> Option<TransportVerb> {
    TRANSPORT_PREFIX_BINDINGS
        .iter()
        .find(|b| b.key == code)
        .map(|b| b.verb)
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct WindowBinding {
    pub key: KeyCode,
    pub verb: WindowVerb,
    pub hint: Option<(&'static str, &'static str)>,
}

pub(crate) const WINDOW_PREFIX_BINDINGS: &[WindowBinding] = &[
    WindowBinding {
        key: ch('z'),
        verb: WindowVerb::ZoomActive,
        hint: Some(("z", "zoom deck")),
    },
    WindowBinding {
        key: ch('='),
        verb: WindowVerb::ZoomViewIn,
        hint: Some(("=/-/0", "zoom view")),
    },
    WindowBinding {
        key: ch('+'),
        verb: WindowVerb::ZoomViewIn,
        hint: None,
    },
    WindowBinding {
        key: ch('-'),
        verb: WindowVerb::ZoomViewOut,
        hint: None,
    },
    WindowBinding {
        key: ch('0'),
        verb: WindowVerb::ZoomViewReset,
        hint: None,
    },
    WindowBinding {
        key: ch('1'),
        verb: WindowVerb::LayoutPreset(1),
        hint: Some(("1–4", "layout preset")),
    },
    WindowBinding {
        key: ch('2'),
        verb: WindowVerb::LayoutPreset(2),
        hint: None,
    },
    WindowBinding {
        key: ch('3'),
        verb: WindowVerb::LayoutPreset(3),
        hint: None,
    },
    WindowBinding {
        key: ch('4'),
        verb: WindowVerb::LayoutPreset(4),
        hint: None,
    },
    WindowBinding {
        key: ch('p'),
        verb: WindowVerb::TogglePin,
        hint: Some(("p", "pin/unpin")),
    },
    WindowBinding {
        key: ch('x'),
        verb: WindowVerb::CloseDeck,
        hint: Some(("x", "close")),
    },
    WindowBinding {
        key: ch('o'),
        verb: WindowVerb::OnlyDeck,
        hint: Some(("o", "close others")),
    },
    WindowBinding {
        key: ch('h'),
        verb: WindowVerb::FocusLeft,
        hint: Some(("hjkl", "focus deck")),
    },
    WindowBinding {
        key: ch('j'),
        verb: WindowVerb::FocusDown,
        hint: None,
    },
    WindowBinding {
        key: ch('k'),
        verb: WindowVerb::FocusUp,
        hint: None,
    },
    WindowBinding {
        key: ch('l'),
        verb: WindowVerb::FocusRight,
        hint: None,
    },
    WindowBinding {
        key: ch('w'),
        verb: WindowVerb::CycleFocus,
        hint: Some(("w", "next")),
    },
    WindowBinding {
        key: KeyCode::Tab,
        verb: WindowVerb::CycleFocus,
        hint: None,
    },
];

pub(crate) fn resolve_window_prefix(code: KeyCode) -> Option<WindowVerb> {
    WINDOW_PREFIX_BINDINGS
        .iter()
        .find(|b| b.key == code)
        .map(|b| b.verb)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ArrangeViewBinding {
    pub key: KeyCode,
    pub view: Option<ArrangeView>,
    pub hint: Option<(&'static str, &'static str)>,
}

pub(crate) const ARRANGE_VIEWS_PREFIX_BINDINGS: &[ArrangeViewBinding] = &[
    ArrangeViewBinding {
        key: ch('p'),
        view: Some(ArrangeView::Placements),
        hint: Some(("p", "placements")),
    },
    ArrangeViewBinding {
        key: ch('o'),
        view: Some(ArrangeView::Overview),
        hint: Some(("o", "evaluated overview")),
    },
    ArrangeViewBinding {
        key: ch('r'),
        view: Some(ArrangeView::Roll),
        hint: Some(("r", "lane roll")),
    },
    ArrangeViewBinding {
        key: KeyCode::Enter,
        view: None,
        hint: None,
    },
];

pub(crate) fn resolve_arrange_views_prefix(
    code: KeyCode,
    current: ArrangeView,
) -> Option<ArrangeView> {
    ARRANGE_VIEWS_PREFIX_BINDINGS
        .iter()
        .find(|b| b.key == code)
        .map(|b| b.view.unwrap_or(current))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn normal_bindings_have_zero_same_specificity_collisions_in_every_scope() {
        for &scope in NormalScope::ALL {
            let mut seen: Vec<(KeyCode, u8, NormalVerb)> = Vec::new();
            for b in NORMAL_BINDINGS {
                if !b.scope.matches(scope) {
                    continue;
                }
                let spec = b.scope.specificity();
                if let Some(&(_, _, prev_verb)) =
                    seen.iter().find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate Normal binding in scope {scope:?} at specificity {spec} for {:?}: {prev_verb:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen.push((b.key, spec, b.verb));
            }
        }
    }

    #[test]
    fn edit_bindings_have_zero_same_specificity_collisions_in_every_scope() {
        for &scope in NormalScope::ALL {
            let mut seen: Vec<(KeyCode, u8, EditVerb)> = Vec::new();
            for b in EDIT_BINDINGS {
                if !b.scope.matches(scope) {
                    continue;
                }
                let spec = b.scope.specificity();
                if let Some(&(_, _, prev_verb)) =
                    seen.iter().find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate Edit binding in scope {scope:?} at specificity {spec} for {:?}: {prev_verb:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen.push((b.key, spec, b.verb));
            }
        }
    }

    #[test]
    fn normal_mode_binds_e_to_edit_and_ampersand_to_links_leaving_punctuation_unbound() {
        for &scope in NormalScope::ALL {
            let e = resolve_normal_binding(scope, KeyCode::Char('e')).expect("e bound");
            assert_eq!(e.verb, NormalVerb::EnterEdit);
            let links = resolve_normal_binding(scope, KeyCode::Char('&')).expect("& bound");
            assert_eq!(links.verb, NormalVerb::OpenLinksMenu);
            let menu = resolve_normal_binding(scope, KeyCode::Char(';')).expect("; bound");
            assert_eq!(menu.verb, NormalVerb::OpenContextMenu);
            for ch in [',', '.', '<', '>'] {
                assert!(
                    resolve_normal_binding(scope, KeyCode::Char(ch)).is_none(),
                    "Normal mode must not bind {ch:?} in {scope:?}"
                );
            }
        }
    }

    #[test]
    fn prefix_tables_have_unique_keys_and_nonempty_hints() {
        let mut go_keys = HashSet::new();
        for b in GO_PREFIX_BINDINGS {
            assert!(go_keys.insert(b.key), "Duplicate Go prefix key {:?}", b.key);
        }
        assert!(GO_PREFIX_BINDINGS.iter().any(|b| b.hint.is_some()));

        let mut transport_keys = HashSet::new();
        for b in TRANSPORT_PREFIX_BINDINGS {
            assert!(
                transport_keys.insert(b.key),
                "Duplicate Transport prefix key {:?}",
                b.key
            );
        }
        assert!(TRANSPORT_PREFIX_BINDINGS.iter().any(|b| b.hint.is_some()));

        let mut window_keys = HashSet::new();
        for b in WINDOW_PREFIX_BINDINGS {
            assert!(
                window_keys.insert(b.key),
                "Duplicate Window prefix key {:?}",
                b.key
            );
        }
        assert!(WINDOW_PREFIX_BINDINGS.iter().any(|b| b.hint.is_some()));

        let mut views_keys = HashSet::new();
        for b in ARRANGE_VIEWS_PREFIX_BINDINGS {
            assert!(
                views_keys.insert(b.key),
                "Duplicate ArrangeViews prefix key {:?}",
                b.key
            );
        }
        assert!(ARRANGE_VIEWS_PREFIX_BINDINGS
            .iter()
            .any(|b| b.hint.is_some()));
    }

    #[test]
    fn pattern_bar_jumps_and_derived_source_chips_are_consistent_across_pattern_scopes() {
        for scope in [
            NormalScope::PatternNotes,
            NormalScope::PatternValues,
            NormalScope::PatternRhythm,
            NormalScope::PatternDerived,
            NormalScope::PatternGenerator,
        ] {
            let prev = resolve_normal_binding(scope, KeyCode::Char('{'))
                .expect("{ must jump prev bar in every Pattern scope");
            assert_eq!(prev.verb, NormalVerb::JumpBarPrev);
            assert!(prev.repeatable);
            let next = resolve_normal_binding(scope, KeyCode::Char('}'))
                .expect("} must jump next bar in every Pattern scope");
            assert_eq!(next.verb, NormalVerb::JumpBarNext);
            assert!(next.repeatable);
        }
        let chip_prev = resolve_normal_binding(NormalScope::PatternDerived, KeyCode::Char('H'))
            .expect("H must cycle SOURCES chips on derived patterns");
        assert_eq!(chip_prev.verb, NormalVerb::CyclePatternSourcePrev);
        assert!(chip_prev.repeatable);
        let chip_next = resolve_normal_binding(NormalScope::PatternDerived, KeyCode::Char('L'))
            .expect("L must cycle SOURCES chips on derived patterns");
        assert_eq!(chip_next.verb, NormalVerb::CyclePatternSourceNext);
        assert!(chip_next.repeatable);
    }

    #[test]
    fn chord_and_overlay_tables_have_zero_same_specificity_collisions() {
        // 1. Global Ctrl / Ctrl+Shift chords: zero overlap for every (ChordContext, shifted).
        for &ctx in ChordContext::ALL {
            for shifted in [false, true] {
                let mut seen: Vec<(KeyCode, ChordVerb)> = Vec::new();
                for b in CHORD_BINDINGS {
                    if !b.scope.matches(ctx) || !b.modifier.matches(shifted) {
                        continue;
                    }
                    if let Some(&(_, prev_verb)) = seen.iter().find(|&&(k, _)| k == b.key) {
                        panic!(
                            "Duplicate Chord binding in {ctx:?} (shifted={shifted}) for {:?}: {prev_verb:?} vs {:?}",
                            b.key, b.verb
                        );
                    }
                    seen.push((b.key, b.verb));
                }
            }
        }

        // 2. Single-mode overlay tables: unique keys.
        let mut help_keys = HashSet::new();
        for b in HELP_BINDINGS {
            assert!(help_keys.insert(b.key), "Duplicate Help key {:?}", b.key);
        }
        let mut confirm_keys = HashSet::new();
        for b in CONFIRM_BINDINGS {
            assert!(
                confirm_keys.insert(b.key),
                "Duplicate Confirm key {:?}",
                b.key
            );
        }
        let mut inspect_keys = HashSet::new();
        for b in INSPECT_BINDINGS {
            assert!(
                inspect_keys.insert(b.key),
                "Duplicate Inspect key {:?}",
                b.key
            );
        }
        let mut tutorial_keys = HashSet::new();
        for b in TUTORIAL_BINDINGS {
            assert!(
                tutorial_keys.insert(b.key),
                "Duplicate Tutorial key {:?}",
                b.key
            );
        }
        let mut fh_save_keys = HashSet::new();
        for b in FILE_HUB_SAVE_BINDINGS {
            assert!(
                fh_save_keys.insert(b.key),
                "Duplicate FileHub Save key {:?}",
                b.key
            );
        }

        // 3. Dual-mode overlays (`Browse` / `Edit`): zero same-specificity collisions.
        for &mode in OverlaySubMode::ALL {
            let mut seen_settings: Vec<(KeyCode, u8, SettingsVerb)> = Vec::new();
            for b in SETTINGS_BINDINGS {
                if !b.mode.matches(mode) {
                    continue;
                }
                let spec = b.mode.specificity();
                if let Some(&(_, _, prev)) = seen_settings
                    .iter()
                    .find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate Settings binding in {mode:?} (spec {spec}) for {:?}: {prev:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen_settings.push((b.key, spec, b.verb));
            }

            let mut seen_sp: Vec<(KeyCode, u8, SongPropsVerb)> = Vec::new();
            for b in SONG_PROPS_BINDINGS {
                if !b.mode.matches(mode) {
                    continue;
                }
                let spec = b.mode.specificity();
                if let Some(&(_, _, prev)) =
                    seen_sp.iter().find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate SongProperties binding in {mode:?} (spec {spec}) for {:?}: {prev:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen_sp.push((b.key, spec, b.verb));
            }

            let mut seen_exp: Vec<(KeyCode, u8, FileHubExportVerb)> = Vec::new();
            for b in FILE_HUB_EXPORT_BINDINGS {
                if !b.mode.matches(mode) {
                    continue;
                }
                let spec = b.mode.specificity();
                if let Some(&(_, _, prev)) =
                    seen_exp.iter().find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate FileHub Export binding in {mode:?} (spec {spec}) for {:?}: {prev:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen_exp.push((b.key, spec, b.verb));
            }
        }
    }

    #[test]
    fn every_verb_variant_is_bound_in_its_declarative_table() {
        // Exhaustive tag matchers guarantee any newly added verb variant causes a compile error
        // until it is both accounted for and bound in its table.
        let normal_bound: HashSet<NormalVerb> = NORMAL_BINDINGS.iter().map(|b| b.verb).collect();
        let expected_normal = [
            NormalVerb::ToggleFromHere,
            NormalVerb::EnterEdit,
            NormalVerb::EnterArrangeViews,
            NormalVerb::EnterGo,
            NormalVerb::EnterTransport,
            NormalVerb::EnterWindow,
            NormalVerb::OpenPalette,
            NormalVerb::OpenHelp,
            NormalVerb::OpenSearch,
            NormalVerb::TogglePlay,
            NormalVerb::UndoOrPopStaged,
            NormalVerb::Redo,
            NormalVerb::ToggleStage,
            NormalVerb::ToggleMidiLearn,
            NormalVerb::ToggleMidiRecord,
            NormalVerb::BeginCreate,
            NormalVerb::BrowseSamples,
            NormalVerb::OpenLinksMenu,
            NormalVerb::OpenContextMenu,
            NormalVerb::RepeatLast,
            NormalVerb::ToggleSongLoop,
            NormalVerb::BackspaceAction,
            NormalVerb::CycleFocusNext,
            NormalVerb::CycleFocusPrev,
            NormalVerb::ZoomIn,
            NormalVerb::ZoomOut,
            NormalVerb::MoveLeft,
            NormalVerb::MoveRight,
            NormalVerb::MoveDown,
            NormalVerb::MoveUp,
            NormalVerb::NavigatePagePrev,
            NormalVerb::NavigatePageNext,
            NormalVerb::NavigateEdgeStart,
            NormalVerb::NavigateEdgeEnd,
            NormalVerb::JumpPrev,
            NormalVerb::JumpNext,
            NormalVerb::JumpBarPrev,
            NormalVerb::JumpBarNext,
            NormalVerb::CyclePatternSourcePrev,
            NormalVerb::CyclePatternSourceNext,
            NormalVerb::JumpSectionPrev,
            NormalVerb::JumpSectionNext,
            NormalVerb::MixerPagePrev,
            NormalVerb::MixerPageNext,
            NormalVerb::OpenCurrent,
            NormalVerb::Yank,
            NormalVerb::PasteAfter,
            NormalVerb::PasteBefore,
            NormalVerb::EnterStepInsert,
            NormalVerb::DerivePattern,
            NormalVerb::EditPattern,
            NormalVerb::FreezePattern,
            NormalVerb::ForkPattern,
            NormalVerb::InspectPattern,
            NormalVerb::AuditionPattern,
            NormalVerb::ClearStepOrDeletePattern,
            NormalVerb::DuplicatePlacement,
            NormalVerb::EditArrangeTarget,
            NormalVerb::DeleteArrangeTarget,
            NormalVerb::SetLoopStart,
            NormalVerb::SetLoopEnd,
            NormalVerb::ToggleLaneMute,
            NormalVerb::ToggleLaneSolo,
            NormalVerb::ToggleFoldSharedLanes,
            NormalVerb::ClearChannelMeters,
            NormalVerb::ToggleMixerInsertBypass,
            NormalVerb::ChannelBypassOrJumpPrev,
            NormalVerb::MoveMixerInsert,
            NormalVerb::OpenSelectedChannel,
            NormalVerb::CreateChannel,
            NormalVerb::CreateEffect,
            NormalVerb::OpenMixerAddPicker,
            NormalVerb::CreateSend,
            NormalVerb::CreateDuck,
            NormalVerb::RenameMixerTarget,
            NormalVerb::RenameChannelTarget,
            NormalVerb::RenameEffect,
            NormalVerb::MoveFocusedEffect,
            NormalVerb::DeleteChannel,
            NormalVerb::DeleteEffect,
            NormalVerb::ToggleChannelMute,
            NormalVerb::ToggleChannelSolo,
            NormalVerb::ToggleEffectBypass,
            NormalVerb::OpenFilterGrooves,
            NormalVerb::ForkFilterGroove,
            NormalVerb::OpenPresetBrowser,
            NormalVerb::AuditionLane,
            NormalVerb::LaneReplaceOrRename,
            NormalVerb::LaneAddTransform,
            NormalVerb::LaneDelete,
            NormalVerb::ChainBypassOrJumpPrev,
            NormalVerb::PlacementReplace,
            NormalVerb::PlacementAddTransform,
            NormalVerb::PlacementVary,
            NormalVerb::PlacementFork,
            NormalVerb::PlacementOpenLocal,
            NormalVerb::PlacementClearExceptions,
            NormalVerb::PlacementAudition,
            NormalVerb::TakeToggleVisualMark,
            NormalVerb::TakeDiscard,
            NormalVerb::TakeLoadFile,
            NormalVerb::GraphToggleMode,
            NormalVerb::GraphRouteOutput,
            NormalVerb::GraphOpenAddPicker,
            NormalVerb::GraphAddModulation,
            NormalVerb::GraphUnlinkAll,
            NormalVerb::CompAddTransform,
            NormalVerb::CompEditNode,
            NormalVerb::DevicesPrevTab,
            NormalVerb::DevicesNextTab,
            NormalVerb::AudioRescanDevices,
            NormalVerb::MidiAddMapping,
            NormalVerb::MidiCycleProfileNext,
            NormalVerb::MidiCycleProfilePrev,
            NormalVerb::MidiRescanPorts,
            NormalVerb::MidiToggleMappingInvert,
            NormalVerb::MidiClearUserMappings,
            NormalVerb::MacroSelectSlot(0),
            NormalVerb::MacroSelectSlot(1),
            NormalVerb::MacroSelectSlot(2),
            NormalVerb::MacroSelectSlot(3),
            NormalVerb::MacroSelectSlot(4),
            NormalVerb::MacroSelectSlot(5),
            NormalVerb::MacroSelectSlot(6),
            NormalVerb::MacroSelectSlot(7),
            NormalVerb::MacroAddBinding,
            NormalVerb::MacroRename,
            NormalVerb::MacroInvertBinding,
            NormalVerb::MacroClear,
            NormalVerb::BankToggleMode,
            NormalVerb::BankAddLaunchOrLane,
            NormalVerb::BankEditLaunchable,
            NormalVerb::BankDropLaunchable,
            NormalVerb::BankAuditionLaunch,
            NormalVerb::SampleScrubCoarsePrev,
            NormalVerb::SampleScrubCoarseNext,
            NormalVerb::SampleToggleZeroSnap,
            NormalVerb::SampleClearSlices,
            NormalVerb::SampleRenameSlice,
            NormalVerb::SampleAuditionSlice,
            NormalVerb::SampleBrowseAssign,
            NormalVerb::SampleOpenEditPicker,
            NormalVerb::SampleTrim,
            NormalVerb::SampleNormalize,
            NormalVerb::SampleSliceToKit,
            NormalVerb::SampleWriteRiffMetadata,
            NormalVerb::RackPrevTab,
            NormalVerb::RackNextTab,
            NormalVerb::RackAudition,
            NormalVerb::RackRouteOutput,
            NormalVerb::RackDeleteInstrument,
            NormalVerb::RackRenameFocused,
            NormalVerb::RackOpenWaveform,
            NormalVerb::RackTogglePin,
            NormalVerb::RackPanelPrevPill,
            NormalVerb::RackPanelNextPill,
            NormalVerb::RackAddModule,
            NormalVerb::RackPatchbayPrevCable,
            NormalVerb::RackPatchbayNextCable,
            NormalVerb::RackPatchbayConnect,
            NormalVerb::RackPatchbayEditCableAmount,
            NormalVerb::RackAddZone,
            NormalVerb::RackDuplicateZone,
            NormalVerb::DeleteOrUnlink,
        ];
        for v in expected_normal {
            // Exhaustive match enforces compile-time completeness if NormalVerb grows.
            let _exhaustive = match v {
                NormalVerb::ToggleFromHere
                | NormalVerb::EnterEdit
                | NormalVerb::EnterArrangeViews
                | NormalVerb::EnterGo
                | NormalVerb::EnterTransport
                | NormalVerb::EnterWindow
                | NormalVerb::OpenPalette
                | NormalVerb::OpenHelp
                | NormalVerb::OpenSearch
                | NormalVerb::TogglePlay
                | NormalVerb::UndoOrPopStaged
                | NormalVerb::Redo
                | NormalVerb::ToggleStage
                | NormalVerb::ToggleMidiLearn
                | NormalVerb::ToggleMidiRecord
                | NormalVerb::BeginCreate
                | NormalVerb::BrowseSamples
                | NormalVerb::OpenLinksMenu
                | NormalVerb::OpenContextMenu
                | NormalVerb::RepeatLast
                | NormalVerb::ToggleSongLoop
                | NormalVerb::BackspaceAction
                | NormalVerb::CycleFocusNext
                | NormalVerb::CycleFocusPrev
                | NormalVerb::ZoomIn
                | NormalVerb::ZoomOut
                | NormalVerb::MoveLeft
                | NormalVerb::MoveRight
                | NormalVerb::MoveDown
                | NormalVerb::MoveUp
                | NormalVerb::NavigatePagePrev
                | NormalVerb::NavigatePageNext
                | NormalVerb::NavigateEdgeStart
                | NormalVerb::NavigateEdgeEnd
                | NormalVerb::JumpPrev
                | NormalVerb::JumpNext
                | NormalVerb::JumpBarPrev
                | NormalVerb::JumpBarNext
                | NormalVerb::CyclePatternSourcePrev
                | NormalVerb::CyclePatternSourceNext
                | NormalVerb::JumpSectionPrev
                | NormalVerb::JumpSectionNext
                | NormalVerb::MixerPagePrev
                | NormalVerb::MixerPageNext
                | NormalVerb::OpenCurrent
                | NormalVerb::Yank
                | NormalVerb::PasteAfter
                | NormalVerb::PasteBefore
                | NormalVerb::EnterStepInsert
                | NormalVerb::DerivePattern
                | NormalVerb::EditPattern
                | NormalVerb::FreezePattern
                | NormalVerb::ForkPattern
                | NormalVerb::InspectPattern
                | NormalVerb::AuditionPattern
                | NormalVerb::ClearStepOrDeletePattern
                | NormalVerb::DuplicatePlacement
                | NormalVerb::EditArrangeTarget
                | NormalVerb::DeleteArrangeTarget
                | NormalVerb::SetLoopStart
                | NormalVerb::SetLoopEnd
                | NormalVerb::ToggleLaneMute
                | NormalVerb::ToggleLaneSolo
                | NormalVerb::ToggleFoldSharedLanes
                | NormalVerb::ClearChannelMeters
                | NormalVerb::ToggleMixerInsertBypass
                | NormalVerb::ChannelBypassOrJumpPrev
                | NormalVerb::MoveMixerInsert
                | NormalVerb::OpenSelectedChannel
                | NormalVerb::CreateChannel
                | NormalVerb::CreateEffect
                | NormalVerb::OpenMixerAddPicker
                | NormalVerb::CreateSend
                | NormalVerb::CreateDuck
                | NormalVerb::RenameMixerTarget
                | NormalVerb::RenameChannelTarget
                | NormalVerb::RenameEffect
                | NormalVerb::MoveFocusedEffect
                | NormalVerb::DeleteChannel
                | NormalVerb::DeleteEffect
                | NormalVerb::ToggleChannelMute
                | NormalVerb::ToggleChannelSolo
                | NormalVerb::ToggleEffectBypass
                | NormalVerb::OpenFilterGrooves
                | NormalVerb::ForkFilterGroove
                | NormalVerb::OpenPresetBrowser
                | NormalVerb::AuditionLane
                | NormalVerb::LaneReplaceOrRename
                | NormalVerb::LaneAddTransform
                | NormalVerb::LaneDelete
                | NormalVerb::ChainBypassOrJumpPrev
                | NormalVerb::PlacementReplace
                | NormalVerb::PlacementAddTransform
                | NormalVerb::PlacementVary
                | NormalVerb::PlacementFork
                | NormalVerb::PlacementOpenLocal
                | NormalVerb::PlacementClearExceptions
                | NormalVerb::PlacementAudition
                | NormalVerb::TakeToggleVisualMark
                | NormalVerb::TakeDiscard
                | NormalVerb::TakeLoadFile
                | NormalVerb::GraphToggleMode
                | NormalVerb::GraphRouteOutput
                | NormalVerb::GraphOpenAddPicker
                | NormalVerb::GraphAddModulation
                | NormalVerb::GraphUnlinkAll
                | NormalVerb::CompAddTransform
                | NormalVerb::CompEditNode
                | NormalVerb::DevicesPrevTab
                | NormalVerb::DevicesNextTab
                | NormalVerb::AudioRescanDevices
                | NormalVerb::MidiAddMapping
                | NormalVerb::MidiCycleProfileNext
                | NormalVerb::MidiCycleProfilePrev
                | NormalVerb::MidiRescanPorts
                | NormalVerb::MidiToggleMappingInvert
                | NormalVerb::MidiClearUserMappings
                | NormalVerb::MacroSelectSlot(_)
                | NormalVerb::MacroAddBinding
                | NormalVerb::MacroRename
                | NormalVerb::MacroInvertBinding
                | NormalVerb::MacroClear
                | NormalVerb::BankToggleMode
                | NormalVerb::BankAddLaunchOrLane
                | NormalVerb::BankEditLaunchable
                | NormalVerb::BankDropLaunchable
                | NormalVerb::BankAuditionLaunch
                | NormalVerb::SampleScrubCoarsePrev
                | NormalVerb::SampleScrubCoarseNext
                | NormalVerb::SampleToggleZeroSnap
                | NormalVerb::SampleClearSlices
                | NormalVerb::SampleRenameSlice
                | NormalVerb::SampleAuditionSlice
                | NormalVerb::SampleBrowseAssign
                | NormalVerb::SampleOpenEditPicker
                | NormalVerb::SampleTrim
                | NormalVerb::SampleNormalize
                | NormalVerb::SampleSliceToKit
                | NormalVerb::SampleWriteRiffMetadata
                | NormalVerb::RackPrevTab
                | NormalVerb::RackNextTab
                | NormalVerb::RackAudition
                | NormalVerb::RackRouteOutput
                | NormalVerb::RackDeleteInstrument
                | NormalVerb::RackRenameFocused
                | NormalVerb::RackOpenWaveform
                | NormalVerb::RackTogglePin
                | NormalVerb::RackPanelPrevPill
                | NormalVerb::RackPanelNextPill
                | NormalVerb::RackAddModule
                | NormalVerb::RackPatchbayPrevCable
                | NormalVerb::RackPatchbayNextCable
                | NormalVerb::RackPatchbayConnect
                | NormalVerb::RackPatchbayEditCableAmount
                | NormalVerb::RackAddZone
                | NormalVerb::RackDuplicateZone
                | NormalVerb::DeleteOrUnlink => true,
            };
            assert!(
                normal_bound.contains(&v),
                "NormalVerb::{v:?} is never bound in NORMAL_BINDINGS"
            );
        }

        let edit_bound: HashSet<EditVerb> = EDIT_BINDINGS.iter().map(|b| b.verb).collect();
        let expected_edit = [
            EditVerb::TogglePlay,
            EditVerb::UndoOrPopStaged,
            EditVerb::Redo,
            EditVerb::OpenContextMenu,
            EditVerb::RepeatLast,
            EditVerb::ToggleFromHere,
            EditVerb::Audition,
            EditVerb::ToggleMidiLearn,
            EditVerb::ToggleMidiRecord,
            EditVerb::ExitAndCycleFocusNext,
            EditVerb::ExitAndCycleFocusPrev,
            EditVerb::ExactOrActivate,
            EditVerb::ResetFocused,
            EditVerb::ZoomIn,
            EditVerb::ZoomOut,
            EditVerb::AdjustScalar {
                direction: -1,
                coarse: false,
            },
            EditVerb::AdjustScalar {
                direction: 1,
                coarse: false,
            },
            EditVerb::AdjustScalar {
                direction: -1,
                coarse: true,
            },
            EditVerb::AdjustScalar {
                direction: 1,
                coarse: true,
            },
            EditVerb::StepRowNext,
            EditVerb::StepRowPrev,
            EditVerb::ReorderDown,
            EditVerb::ReorderUp,
            EditVerb::JumpGroupNext,
            EditVerb::JumpGroupPrev,
            EditVerb::ToggleMute,
            EditVerb::ToggleSolo,
            EditVerb::ToggleInsertBypass,
            EditVerb::ChannelBypassOrJumpPrev,
            EditVerb::ChainBypassOrJumpPrev,
            EditVerb::InvertMacroRange,
            EditVerb::MacroSelectSlot(0),
            EditVerb::MacroSelectSlot(7),
            EditVerb::CycleCableNext,
            EditVerb::CycleCablePrev,
            EditVerb::PatchbayConnect,
            EditVerb::PatchbayCut,
            EditVerb::PatchbayPin,
            EditVerb::MovePlacementHoriz {
                direction: -1,
                coarse: false,
            },
            EditVerb::MovePlacementHoriz {
                direction: 1,
                coarse: true,
            },
            EditVerb::MovePlacementLaneOrReorder(1),
            EditVerb::MovePlacementLaneOrReorder(-1),
            EditVerb::ResizePlacement {
                direction: -1,
                coarse: false,
            },
            EditVerb::ResizePlacement {
                direction: 1,
                coarse: true,
            },
            EditVerb::DuplicatePlacement,
            EditVerb::DeletePlacement,
            EditVerb::EditArrangeTarget,
            EditVerb::TogglePlacementScope,
            EditVerb::SilenceLaneAtCursor,
            EditVerb::CaptureIntoSection,
            EditVerb::DetachSectionAtCursor,
            EditVerb::WrapPlacementChain,
            EditVerb::EditNotePitch {
                direction: -1,
                octave: false,
            },
            EditVerb::EditNotePitch {
                direction: 1,
                octave: true,
            },
            EditVerb::EditNoteGate {
                direction: -1,
                coarse: false,
            },
            EditVerb::EditNoteGate {
                direction: 1,
                coarse: true,
            },
            EditVerb::EditNoteVelocity {
                direction: -1,
                coarse: false,
            },
            EditVerb::EditNoteVelocity {
                direction: 1,
                coarse: true,
            },
            EditVerb::EditNoteProbability(1),
            EditVerb::EditNoteProbability(-1),
            EditVerb::EditNoteRetrigger(1),
            EditVerb::EditNoteRetrigger(-1),
            EditVerb::EditNoteOffset {
                direction: -1,
                grid: true,
            },
            EditVerb::EditNoteOffset {
                direction: 1,
                grid: false,
            },
            EditVerb::EditAccidental(-1),
            EditVerb::EditAccidental(1),
            EditVerb::CycleStepCondition(1),
            EditVerb::CycleStepCondition(-1),
            EditVerb::StackChordVoice,
            EditVerb::AddSubStepEvent,
            EditVerb::SubdivideStep,
            EditVerb::StepNoteVoice(1),
            EditVerb::StepNoteVoice(-1),
            EditVerb::ToggleNoteMute,
            EditVerb::DeleteSelectedVoice,
            EditVerb::ClearCurrentStep,
            EditVerb::SwitchToStepInsert,
            EditVerb::EditValue {
                direction: -1,
                coarse: false,
            },
            EditVerb::EditValue {
                direction: 1,
                coarse: true,
            },
            EditVerb::SlideValuePoint {
                direction: -1,
                coarse: false,
            },
            EditVerb::SlideValuePoint {
                direction: 1,
                coarse: true,
            },
            EditVerb::BeginValueMode,
            EditVerb::DeleteValuePoint,
            EditVerb::StepPatternCursor(-1),
            EditVerb::StepPatternCursor(1),
            EditVerb::ToggleRhythmHit,
            EditVerb::JumpEventNext,
            EditVerb::JumpEventPrev,
            EditVerb::JumpBarPrev,
            EditVerb::JumpBarNext,
            EditVerb::EditPatternDef,
            EditVerb::CompAddTransform,
            EditVerb::CompRemoveTransform,
            EditVerb::CompEditNode,
            EditVerb::SampleCropStart,
            EditVerb::SampleCropEnd,
            EditVerb::SampleLoopStart,
            EditVerb::SampleLoopEnd,
            EditVerb::SampleCycleLoopMode,
            EditVerb::SampleToggleSnap,
            EditVerb::SampleSplit,
            EditVerb::SampleDeleteSlice,
            EditVerb::SampleClearSlices,
            EditVerb::SampleAutoSlice,
            EditVerb::SampleGridSlice,
        ];
        for v in expected_edit {
            let _exhaustive = match v {
                EditVerb::TogglePlay
                | EditVerb::UndoOrPopStaged
                | EditVerb::Redo
                | EditVerb::OpenContextMenu
                | EditVerb::RepeatLast
                | EditVerb::ToggleFromHere
                | EditVerb::Audition
                | EditVerb::ToggleMidiLearn
                | EditVerb::ToggleMidiRecord
                | EditVerb::ExitAndCycleFocusNext
                | EditVerb::ExitAndCycleFocusPrev
                | EditVerb::ExactOrActivate
                | EditVerb::ResetFocused
                | EditVerb::ZoomIn
                | EditVerb::ZoomOut
                | EditVerb::AdjustScalar { .. }
                | EditVerb::StepRowNext
                | EditVerb::StepRowPrev
                | EditVerb::ReorderDown
                | EditVerb::ReorderUp
                | EditVerb::JumpGroupNext
                | EditVerb::JumpGroupPrev
                | EditVerb::ToggleMute
                | EditVerb::ToggleSolo
                | EditVerb::ToggleInsertBypass
                | EditVerb::ChannelBypassOrJumpPrev
                | EditVerb::ChainBypassOrJumpPrev
                | EditVerb::InvertMacroRange
                | EditVerb::MacroSelectSlot(_)
                | EditVerb::CycleCableNext
                | EditVerb::CycleCablePrev
                | EditVerb::PatchbayConnect
                | EditVerb::PatchbayCut
                | EditVerb::PatchbayPin
                | EditVerb::MovePlacementHoriz { .. }
                | EditVerb::MovePlacementLaneOrReorder(_)
                | EditVerb::ResizePlacement { .. }
                | EditVerb::DuplicatePlacement
                | EditVerb::DeletePlacement
                | EditVerb::EditArrangeTarget
                | EditVerb::TogglePlacementScope
                | EditVerb::SilenceLaneAtCursor
                | EditVerb::CaptureIntoSection
                | EditVerb::DetachSectionAtCursor
                | EditVerb::WrapPlacementChain
                | EditVerb::EditNotePitch { .. }
                | EditVerb::EditNoteGate { .. }
                | EditVerb::EditNoteVelocity { .. }
                | EditVerb::EditNoteProbability(_)
                | EditVerb::EditNoteRetrigger(_)
                | EditVerb::EditNoteOffset { .. }
                | EditVerb::EditAccidental(_)
                | EditVerb::CycleStepCondition(_)
                | EditVerb::StackChordVoice
                | EditVerb::AddSubStepEvent
                | EditVerb::SubdivideStep
                | EditVerb::StepNoteVoice(_)
                | EditVerb::ToggleNoteMute
                | EditVerb::DeleteSelectedVoice
                | EditVerb::ClearCurrentStep
                | EditVerb::SwitchToStepInsert
                | EditVerb::EditValue { .. }
                | EditVerb::SlideValuePoint { .. }
                | EditVerb::BeginValueMode
                | EditVerb::DeleteValuePoint
                | EditVerb::StepPatternCursor(_)
                | EditVerb::ToggleRhythmHit
                | EditVerb::JumpEventNext
                | EditVerb::JumpEventPrev
                | EditVerb::JumpBarPrev
                | EditVerb::JumpBarNext
                | EditVerb::EditPatternDef
                | EditVerb::CompAddTransform
                | EditVerb::CompRemoveTransform
                | EditVerb::CompEditNode
                | EditVerb::SampleCropStart
                | EditVerb::SampleCropEnd
                | EditVerb::SampleLoopStart
                | EditVerb::SampleLoopEnd
                | EditVerb::SampleCycleLoopMode
                | EditVerb::SampleToggleSnap
                | EditVerb::SampleSplit
                | EditVerb::SampleDeleteSlice
                | EditVerb::SampleClearSlices
                | EditVerb::SampleAutoSlice
                | EditVerb::SampleGridSlice => true,
            };
            assert!(
                edit_bound.contains(&v),
                "EditVerb::{v:?} is never bound in EDIT_BINDINGS"
            );
        }

        let chord_bound: HashSet<ChordVerb> = CHORD_BINDINGS.iter().map(|b| b.verb).collect();
        let expected_chords = [
            ChordVerb::CancelOrQuit,
            ChordVerb::ToggleJam,
            ChordVerb::ZoomIn,
            ChordVerb::ZoomOut,
            ChordVerb::ZoomReset,
            ChordVerb::OpenPalette,
            ChordVerb::ToggleHelp,
            ChordVerb::Undo,
            ChordVerb::Redo,
            ChordVerb::OpenFileHubQuick,
            ChordVerb::OpenSaveAs,
            ChordVerb::OpenExport,
            ChordVerb::OpenSongProperties,
            ChordVerb::OpenSettings,
            ChordVerb::BrowseSamples,
            ChordVerb::BeginCreate,
            ChordVerb::SaveConfig,
            ChordVerb::SaveActive,
            ChordVerb::EnterWindowPrefix,
            ChordVerb::FocusDeck(DeckKind::Arrange),
            ChordVerb::FocusDeck(DeckKind::Pattern),
            ChordVerb::FocusDeck(DeckKind::Bank),
            ChordVerb::FocusDeck(DeckKind::Mixer),
            ChordVerb::FocusDeck(DeckKind::Instrument),
            ChordVerb::FocusDeck(DeckKind::Macros),
            ChordVerb::FocusDeck(DeckKind::Take),
            ChordVerb::FocusDeck(DeckKind::Graph),
            ChordVerb::FocusDeck(DeckKind::Midi),
            ChordVerb::FocusDeck(DeckKind::Output),
        ];
        for v in expected_chords {
            let _exhaustive = match v {
                ChordVerb::CancelOrQuit
                | ChordVerb::ToggleJam
                | ChordVerb::ZoomIn
                | ChordVerb::ZoomOut
                | ChordVerb::ZoomReset
                | ChordVerb::OpenPalette
                | ChordVerb::ToggleHelp
                | ChordVerb::Undo
                | ChordVerb::Redo
                | ChordVerb::OpenFileHubQuick
                | ChordVerb::OpenSaveAs
                | ChordVerb::OpenExport
                | ChordVerb::OpenSongProperties
                | ChordVerb::OpenSettings
                | ChordVerb::BrowseSamples
                | ChordVerb::BeginCreate
                | ChordVerb::SaveConfig
                | ChordVerb::SaveActive
                | ChordVerb::EnterWindowPrefix
                | ChordVerb::FocusDeck(_) => true,
            };
            assert!(
                chord_bound.contains(&v),
                "ChordVerb::{v:?} is never bound in CHORD_BINDINGS"
            );
        }

        let go_bound: HashSet<GoVerb> = GO_PREFIX_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            GoVerb::Deck(DeckKind::Arrange),
            GoVerb::Deck(DeckKind::Bank),
            GoVerb::Deck(DeckKind::Pattern),
            GoVerb::Deck(DeckKind::Sample),
            GoVerb::Deck(DeckKind::Mixer),
            GoVerb::Deck(DeckKind::Take),
            GoVerb::Deck(DeckKind::Graph),
            GoVerb::Deck(DeckKind::Midi),
            GoVerb::Deck(DeckKind::Macros),
            GoVerb::Deck(DeckKind::Instrument),
            GoVerb::Deck(DeckKind::Output),
            GoVerb::EnterJam,
            GoVerb::FileHub,
            GoVerb::LinksMenu,
            GoVerb::SongProperties,
            GoVerb::Settings,
            GoVerb::BrowseSamples,
            GoVerb::FollowSource,
            GoVerb::EdgeStart,
            GoVerb::EdgeEnd,
        ] {
            let _exhaustive = match v {
                GoVerb::Deck(_)
                | GoVerb::EnterJam
                | GoVerb::FileHub
                | GoVerb::LinksMenu
                | GoVerb::SongProperties
                | GoVerb::Settings
                | GoVerb::BrowseSamples
                | GoVerb::FollowSource
                | GoVerb::EdgeStart
                | GoVerb::EdgeEnd => true,
            };
            assert!(go_bound.contains(&v), "GoVerb::{v:?} unbound");
        }

        let transport_bound: HashSet<TransportVerb> =
            TRANSPORT_PREFIX_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            TransportVerb::ToggleFollow,
            TransportVerb::CueBar,
            TransportVerb::LoopSection,
            TransportVerb::ClearLoop,
            TransportVerb::CancelAllPending,
            TransportVerb::CycleLaunchBoundary,
            TransportVerb::OpenCyclePicker,
            TransportVerb::ToggleEditTiming,
            TransportVerb::CycleEndRule,
            TransportVerb::Stop,
            TransportVerb::ToggleTakeArmed,
            TransportVerb::RestartLoop,
            TransportVerb::ToggleAudioRecord,
            TransportVerb::OpenRecordDialog,
            TransportVerb::CycleInputMonitor,
            TransportVerb::CueCursor,
            TransportVerb::PlayCursor,
            TransportVerb::ClearMeters,
            TransportVerb::OpenBounceDialog,
        ] {
            let _exhaustive = match v {
                TransportVerb::ToggleFollow
                | TransportVerb::CueBar
                | TransportVerb::LoopSection
                | TransportVerb::ClearLoop
                | TransportVerb::CancelAllPending
                | TransportVerb::CycleLaunchBoundary
                | TransportVerb::OpenCyclePicker
                | TransportVerb::ToggleEditTiming
                | TransportVerb::CycleEndRule
                | TransportVerb::Stop
                | TransportVerb::ToggleTakeArmed
                | TransportVerb::RestartLoop
                | TransportVerb::ToggleAudioRecord
                | TransportVerb::OpenRecordDialog
                | TransportVerb::CycleInputMonitor
                | TransportVerb::CueCursor
                | TransportVerb::PlayCursor
                | TransportVerb::ClearMeters
                | TransportVerb::OpenBounceDialog => true,
            };
            assert!(transport_bound.contains(&v), "TransportVerb::{v:?} unbound");
        }

        let window_bound: HashSet<WindowVerb> =
            WINDOW_PREFIX_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            WindowVerb::CycleFocus,
            WindowVerb::ZoomActive,
            WindowVerb::TogglePin,
            WindowVerb::CloseDeck,
            WindowVerb::OnlyDeck,
            WindowVerb::FocusLeft,
            WindowVerb::FocusDown,
            WindowVerb::FocusUp,
            WindowVerb::FocusRight,
            WindowVerb::ZoomViewIn,
            WindowVerb::ZoomViewOut,
            WindowVerb::ZoomViewReset,
            WindowVerb::LayoutPreset(1),
            WindowVerb::LayoutPreset(2),
            WindowVerb::LayoutPreset(3),
            WindowVerb::LayoutPreset(4),
        ] {
            let _exhaustive = match v {
                WindowVerb::CycleFocus
                | WindowVerb::ZoomActive
                | WindowVerb::TogglePin
                | WindowVerb::CloseDeck
                | WindowVerb::OnlyDeck
                | WindowVerb::FocusLeft
                | WindowVerb::FocusDown
                | WindowVerb::FocusUp
                | WindowVerb::FocusRight
                | WindowVerb::ZoomViewIn
                | WindowVerb::ZoomViewOut
                | WindowVerb::ZoomViewReset
                | WindowVerb::LayoutPreset(_) => true,
            };
            assert!(window_bound.contains(&v), "WindowVerb::{v:?} unbound");
        }

        // Overlay verbs reachability
        let help_bound: HashSet<HelpVerb> = HELP_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            HelpVerb::Close,
            HelpVerb::StartSearch,
            HelpVerb::PrevTab,
            HelpVerb::NextTab,
            HelpVerb::TogglePlay,
            HelpVerb::ScrollDown,
            HelpVerb::ScrollUp,
            HelpVerb::ScrollTop,
            HelpVerb::ScrollBottom,
            HelpVerb::PageUp,
            HelpVerb::PageDown,
        ] {
            assert!(help_bound.contains(&v), "HelpVerb::{v:?} unbound");
        }
        let settings_bound: HashSet<SettingsVerb> =
            SETTINGS_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            SettingsVerb::EnterEdit,
            SettingsVerb::NextRow,
            SettingsVerb::PrevRow,
            SettingsVerb::FirstRow,
            SettingsVerb::LastRow,
            SettingsVerb::PageUp,
            SettingsVerb::PageDown,
            SettingsVerb::NextGroup,
            SettingsVerb::PrevGroup,
            SettingsVerb::PickCycleBoundary,
            SettingsVerb::AddDir,
            SettingsVerb::RemoveDir,
            SettingsVerb::PickFolderDialog,
            SettingsVerb::ResetConfig,
            SettingsVerb::SaveConfig,
            SettingsVerb::ActivateRow,
            SettingsVerb::Adjust {
                direction: -1,
                coarse: false,
            },
            SettingsVerb::Adjust {
                direction: 1,
                coarse: true,
            },
            SettingsVerb::ResetRow,
        ] {
            assert!(settings_bound.contains(&v), "SettingsVerb::{v:?} unbound");
        }
        let sp_bound: HashSet<SongPropsVerb> = SONG_PROPS_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            SongPropsVerb::Undo,
            SongPropsVerb::Redo,
            SongPropsVerb::EnterEdit,
            SongPropsVerb::NextRow,
            SongPropsVerb::PrevRow,
            SongPropsVerb::FirstRow,
            SongPropsVerb::LastRow,
            SongPropsVerb::PageUp,
            SongPropsVerb::PageDown,
            SongPropsVerb::NextGroup,
            SongPropsVerb::PrevGroup,
            SongPropsVerb::PickCycleBoundary,
            SongPropsVerb::ActivateRow,
            SongPropsVerb::Adjust {
                direction: -1,
                coarse: false,
            },
            SongPropsVerb::Adjust {
                direction: 1,
                coarse: true,
            },
            SongPropsVerb::ResetRow,
        ] {
            assert!(sp_bound.contains(&v), "SongPropsVerb::{v:?} unbound");
        }
        let confirm_bound: HashSet<ConfirmVerb> = CONFIRM_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [ConfirmVerb::SaveAndQuit, ConfirmVerb::Confirm] {
            assert!(confirm_bound.contains(&v), "ConfirmVerb::{v:?} unbound");
        }
        let inspect_bound: HashSet<InspectVerb> = INSPECT_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            InspectVerb::ReloadSamples,
            InspectVerb::ScrollDown,
            InspectVerb::ScrollUp,
            InspectVerb::ScrollTop,
            InspectVerb::ScrollBottom,
            InspectVerb::PageUp,
            InspectVerb::PageDown,
        ] {
            assert!(inspect_bound.contains(&v), "InspectVerb::{v:?} unbound");
        }
        let tutorial_bound: HashSet<TutorialVerb> =
            TUTORIAL_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            TutorialVerb::NextLesson,
            TutorialVerb::PrevLesson,
            TutorialVerb::TryCommand,
        ] {
            assert!(tutorial_bound.contains(&v), "TutorialVerb::{v:?} unbound");
        }
        let fh_save_bound: HashSet<FileHubSaveVerb> =
            FILE_HUB_SAVE_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            FileHubSaveVerb::PrevTab,
            FileHubSaveVerb::NextTab,
            FileHubSaveVerb::NextRow,
            FileHubSaveVerb::PrevRow,
            FileHubSaveVerb::EditPath,
            FileHubSaveVerb::RunRow,
        ] {
            assert!(fh_save_bound.contains(&v), "FileHubSaveVerb::{v:?} unbound");
        }
        let fh_exp_bound: HashSet<FileHubExportVerb> =
            FILE_HUB_EXPORT_BINDINGS.iter().map(|b| b.verb).collect();
        for v in [
            FileHubExportVerb::NextRow,
            FileHubExportVerb::PrevRow,
            FileHubExportVerb::PrevTab,
            FileHubExportVerb::NextTab,
            FileHubExportVerb::EnterEditOrPath,
            FileHubExportVerb::AdjustOption(-1),
            FileHubExportVerb::AdjustOption(1),
            FileHubExportVerb::AdjustCustomBars(4),
            FileHubExportVerb::AdjustCustomBars(-4),
            FileHubExportVerb::ActivateOrRender,
        ] {
            assert!(
                fh_exp_bound.contains(&v),
                "FileHubExportVerb::{v:?} unbound"
            );
        }
    }

    #[test]
    fn supports_edit_mode_covers_exact_21_editable_and_5_non_editable_scopes() {
        assert_eq!(NormalScope::ALL.len(), 26);
        let editable: Vec<NormalScope> = NormalScope::ALL
            .iter()
            .copied()
            .filter(|s| s.supports_edit_mode())
            .collect();
        let non_editable: Vec<NormalScope> = NormalScope::ALL
            .iter()
            .copied()
            .filter(|s| !s.supports_edit_mode())
            .collect();
        assert_eq!(editable.len(), 21);
        assert_eq!(
            non_editable,
            vec![
                NormalScope::ArrangeEvaluated,
                NormalScope::BankMaterial,
                NormalScope::Take,
                NormalScope::GraphSignal,
                NormalScope::Global,
            ]
        );
        // Every editable scope must resolve at least one non-global Edit binding (j/k or h/l).
        for scope in editable {
            let has_edit_action = [KeyCode::Char('h'), KeyCode::Char('j')]
                .into_iter()
                .filter_map(|k| resolve_edit_binding(scope, k))
                .any(|b| b.scope != ScopeSet::Global);
            assert!(
                has_edit_action,
                "Editable scope {scope:?} must have dedicated EDIT_BINDINGS"
            );
        }
    }

    #[test]
    fn repeat_flag_policy_protects_destructive_modal_and_toggle_verbs() {
        // Non-repeatable verbs in Mode::Normal: modals, prefixes, toggles, creates, deletes, renames.
        for b in NORMAL_BINDINGS {
            let must_not_repeat = matches!(
                b.verb,
                NormalVerb::ToggleFromHere
                    | NormalVerb::EnterEdit
                    | NormalVerb::EnterArrangeViews
                    | NormalVerb::EnterGo
                    | NormalVerb::EnterTransport
                    | NormalVerb::EnterWindow
                    | NormalVerb::OpenPalette
                    | NormalVerb::OpenHelp
                    | NormalVerb::OpenSearch
                    | NormalVerb::TogglePlay
                    | NormalVerb::ToggleStage
                    | NormalVerb::ToggleMidiLearn
                    | NormalVerb::ToggleMidiRecord
                    | NormalVerb::BeginCreate
                    | NormalVerb::BrowseSamples
                    | NormalVerb::OpenLinksMenu
                    | NormalVerb::ToggleSongLoop
                    | NormalVerb::OpenCurrent
                    | NormalVerb::PasteAfter
                    | NormalVerb::PasteBefore
                    | NormalVerb::EnterStepInsert
                    | NormalVerb::ClearStepOrDeletePattern
                    | NormalVerb::DeleteArrangeTarget
                    | NormalVerb::ToggleLaneMute
                    | NormalVerb::ToggleLaneSolo
                    | NormalVerb::ToggleFoldSharedLanes
                    | NormalVerb::DeleteChannel
                    | NormalVerb::DeleteEffect
                    | NormalVerb::ToggleChannelMute
                    | NormalVerb::ToggleChannelSolo
                    | NormalVerb::ToggleEffectBypass
                    | NormalVerb::LaneDelete
                    | NormalVerb::TakeDiscard
                    | NormalVerb::GraphUnlinkAll
                    | NormalVerb::MidiClearUserMappings
                    | NormalVerb::MacroClear
                    | NormalVerb::BankDropLaunchable
                    | NormalVerb::SampleClearSlices
                    | NormalVerb::RackDeleteInstrument
                    | NormalVerb::DeleteOrUnlink
            );
            if must_not_repeat {
                assert!(
                    !b.repeatable,
                    "Normal binding {:?} -> {:?} must NOT be repeatable",
                    b.key, b.verb
                );
            }
            let must_repeat = matches!(
                b.verb,
                NormalVerb::MoveLeft
                    | NormalVerb::MoveRight
                    | NormalVerb::MoveDown
                    | NormalVerb::MoveUp
                    | NormalVerb::NavigatePagePrev
                    | NormalVerb::NavigatePageNext
                    | NormalVerb::NavigateEdgeStart
                    | NormalVerb::NavigateEdgeEnd
                    | NormalVerb::JumpPrev
                    | NormalVerb::JumpNext
                    | NormalVerb::ZoomIn
                    | NormalVerb::ZoomOut
                    | NormalVerb::UndoOrPopStaged
                    | NormalVerb::Redo
                    | NormalVerb::SampleScrubCoarsePrev
                    | NormalVerb::SampleScrubCoarseNext
            );
            if must_repeat {
                assert!(
                    b.repeatable,
                    "Normal navigation/zoom/history binding {:?} -> {:?} must be repeatable",
                    b.key, b.verb
                );
            }
        }

        // Only ZoomIn/ZoomOut chords may repeat in CHORD_BINDINGS.
        for b in CHORD_BINDINGS {
            let expected_repeat = matches!(b.verb, ChordVerb::ZoomIn | ChordVerb::ZoomOut);
            assert_eq!(
                b.repeatable, expected_repeat,
                "Chord {:?} -> {:?} repeat policy mismatch",
                b.key, b.verb
            );
        }

        // Confirm overlay must never repeat any binding.
        for b in CONFIRM_BINDINGS {
            assert!(
                !b.repeatable,
                "Confirm binding {:?} -> {:?} must not repeat",
                b.key, b.verb
            );
        }
    }

    #[test]
    fn hints_key_tokens_resolve_in_keymap_across_all_scopes_and_overlays() {
        use crate::hints::{
            confirm_overlay_hints, edit_hints_for_scope, file_hub_export_hints,
            file_hub_save_hints, help_overlay_hints, inspect_overlay_hints, normal_hints_for_scope,
            settings_overlay_hints, song_props_overlay_hints, tutorial_overlay_hints,
            NormalHintFlags,
        };
        use crate::input::parse_key_stroke;

        #[derive(Debug)]
        enum HintToken {
            Esc,
            AltLive,
            Chord(KeyEvent),
            Prefix(char, char),
            Key(KeyCode),
        }

        fn expand_hint_spec(spec: &str) -> Vec<HintToken> {
            let mut out = Vec::new();
            for chunk in spec.split_whitespace() {
                // Standalone `/` is a literal key, not a separator.
                let parts: Vec<&str> = if chunk == "/" {
                    vec!["/"]
                } else {
                    chunk.split('/').collect()
                };
                for part in parts {
                    if part.is_empty() {
                        continue;
                    }
                    if part == "Esc" {
                        out.push(HintToken::Esc);
                    } else if part == "hjkl" {
                        for c in ['h', 'j', 'k', 'l'] {
                            out.push(HintToken::Key(KeyCode::Char(c)));
                        }
                    } else if part == "1–8" {
                        for c in '1'..='8' {
                            out.push(HintToken::Key(KeyCode::Char(c)));
                        }
                    } else if part.starts_with("Alt+") {
                        out.push(HintToken::AltLive);
                    } else if part.starts_with("Ctrl+") {
                        let ev = parse_key_stroke(part)
                            .unwrap_or_else(|e| panic!("Invalid chord hint {part:?}: {e:#}"));
                        out.push(HintToken::Chord(ev));
                    } else if part == "Shift+Enter" || part == "Enter" {
                        out.push(HintToken::Key(KeyCode::Enter));
                    } else if part == "Bksp" {
                        out.push(HintToken::Key(KeyCode::Backspace));
                    } else if part == "Space" {
                        out.push(HintToken::Key(KeyCode::Char(' ')));
                    } else if part == "Tab" {
                        out.push(HintToken::Key(KeyCode::Tab));
                    } else if part.chars().count() == 2 {
                        let mut chars = part.chars();
                        let p = chars.next().unwrap();
                        let k = chars.next().unwrap();
                        assert!(
                            matches!(p, 'g' | 't'),
                            "Unexpected 2-char hint token {part:?} in {spec:?}"
                        );
                        out.push(HintToken::Prefix(p, k));
                    } else if part.chars().count() == 1 {
                        out.push(HintToken::Key(KeyCode::Char(part.chars().next().unwrap())));
                    } else {
                        panic!("Unrecognized hint token {part:?} in {spec:?}");
                    }
                }
            }
            out
        }

        // 1. All 27 Mode::Normal scopes (including dynamic sub-variants).
        let flag_sets = [
            NormalHintFlags::default(),
            NormalHintFlags {
                on_chain: true,
                recording: true,
                visual_take: true,
                take_armed: true,
                pattern_nudgable: true,
            },
        ];
        for &scope in NormalScope::ALL {
            for flags in flag_sets {
                for (spec, desc) in normal_hints_for_scope(scope, flags) {
                    for tok in expand_hint_spec(spec) {
                        match tok {
                            HintToken::Esc | HintToken::AltLive => {}
                            HintToken::Chord(ev) => {
                                assert!(
                                    resolve_chord_binding(ChordContext::Workspace, ev).is_some(),
                                    "Normal hint ({spec:?}, {desc:?}) in {scope:?} chord {ev:?} unresolved"
                                );
                            }
                            HintToken::Prefix(p, k) => {
                                let pb = resolve_normal_binding(scope, KeyCode::Char(p))
                                    .unwrap_or_else(|| {
                                        panic!(
                                            "Prefix {p:?} unbound in {scope:?} for hint {spec:?}"
                                        )
                                    });
                                match p {
                                    'g' => {
                                        assert_eq!(pb.verb, NormalVerb::EnterGo);
                                        assert!(
                                            resolve_go_prefix(KeyCode::Char(k)).is_some(),
                                            "Go prefix {spec:?} unresolved"
                                        );
                                    }
                                    't' => {
                                        assert_eq!(pb.verb, NormalVerb::EnterTransport);
                                        assert!(
                                            resolve_transport_prefix(KeyCode::Char(k)).is_some(),
                                            "Transport prefix {spec:?} unresolved"
                                        );
                                    }
                                    _ => unreachable!(),
                                }
                            }
                            HintToken::Key(code) => {
                                assert!(
                                    resolve_normal_binding(scope, code).is_some(),
                                    "Normal hint ({spec:?}, {desc:?}) key {code:?} unresolved in {scope:?}"
                                );
                            }
                        }
                    }
                }
            }
        }

        // 2. All 21 editable Mode::Edit scopes.
        for &scope in NormalScope::ALL {
            if !scope.supports_edit_mode() {
                continue;
            }
            for (spec, desc) in edit_hints_for_scope(scope) {
                for tok in expand_hint_spec(spec) {
                    match tok {
                        HintToken::Esc | HintToken::AltLive => {}
                        HintToken::Chord(ev) => {
                            assert!(
                                resolve_chord_binding(ChordContext::Workspace, ev).is_some(),
                                "Edit hint ({spec:?}, {desc:?}) chord {ev:?} unresolved"
                            );
                        }
                        HintToken::Prefix(..) => {
                            panic!(
                                "Edit hint ({spec:?}, {desc:?}) must not advertise Normal prefix"
                            )
                        }
                        HintToken::Key(code) => {
                            assert!(
                                resolve_edit_binding(scope, code).is_some(),
                                "Edit hint ({spec:?}, {desc:?}) key {code:?} unresolved in {scope:?}"
                            );
                        }
                    }
                }
            }
        }

        // 3. Declarative overlay hints parity.
        for (editing, mode) in [
            (false, OverlaySubMode::Browse),
            (true, OverlaySubMode::Edit),
        ] {
            for (spec, _) in settings_overlay_hints(editing) {
                for tok in expand_hint_spec(spec) {
                    match tok {
                        HintToken::Esc => {}
                        HintToken::Chord(ev) => {
                            assert!(resolve_chord_binding(ChordContext::Settings, ev).is_some());
                        }
                        HintToken::Key(code) => {
                            assert!(
                                resolve_settings_binding(mode, code).is_some(),
                                "Settings ({mode:?}) hint {spec:?} key {code:?} unresolved"
                            );
                        }
                        other => panic!("Unexpected Settings hint token {other:?}"),
                    }
                }
            }
            for (spec, _) in song_props_overlay_hints(editing) {
                for tok in expand_hint_spec(spec) {
                    match tok {
                        HintToken::Esc => {}
                        HintToken::Key(code) => {
                            assert!(
                                resolve_song_props_binding(mode, code).is_some(),
                                "SongProperties ({mode:?}) hint {spec:?} key {code:?} unresolved"
                            );
                        }
                        other => panic!("Unexpected SongProperties hint token {other:?}"),
                    }
                }
            }
            for (spec, _) in file_hub_export_hints(editing) {
                for tok in expand_hint_spec(spec) {
                    match tok {
                        HintToken::Esc => {}
                        HintToken::Key(code) => {
                            assert!(
                                resolve_file_hub_export_binding(mode, code).is_some(),
                                "FileHub Export ({mode:?}) hint {spec:?} key {code:?} unresolved"
                            );
                        }
                        other => panic!("Unexpected FileHub Export hint token {other:?}"),
                    }
                }
            }
        }
        for (spec, _) in file_hub_save_hints() {
            for tok in expand_hint_spec(spec) {
                if let HintToken::Key(code) = tok {
                    assert!(resolve_file_hub_save_binding(code).is_some());
                }
            }
        }
        for (spec, _) in help_overlay_hints(false) {
            for tok in expand_hint_spec(spec) {
                if let HintToken::Key(code) = tok {
                    assert!(resolve_help_binding(code).is_some());
                }
            }
        }
        for (quit_dirty, untitled) in [(true, false), (true, true), (false, false)] {
            for (spec, _) in confirm_overlay_hints(quit_dirty, untitled) {
                for tok in expand_hint_spec(spec) {
                    if let HintToken::Key(code) = tok {
                        assert!(resolve_confirm_binding(code).is_some());
                    }
                }
            }
        }
        for assets in [false, true] {
            for (spec, _) in inspect_overlay_hints(assets) {
                for tok in expand_hint_spec(spec) {
                    if let HintToken::Key(code) = tok {
                        assert!(resolve_inspect_binding(code).is_some());
                    }
                }
            }
        }
        for (spec, _) in tutorial_overlay_hints() {
            for tok in expand_hint_spec(spec) {
                if let HintToken::Key(code) = tok {
                    assert!(resolve_tutorial_binding(code).is_some());
                }
            }
        }
    }

    #[test]
    fn help_entries_and_edit_hints_reject_keymap_drift() {
        use crate::hints::edit_hints_for_scope;
        use crate::input::parse_key_stroke;
        use crate::view::HELP_ENTRIES;

        // 1. DevicesAudio and DevicesMidi must never advertise dead J/K reorder hints in Edit mode.
        for scope in [NormalScope::DevicesAudio, NormalScope::DevicesMidi] {
            for (keys, desc) in edit_hints_for_scope(scope) {
                assert!(
                    !keys.contains('J') && !keys.contains('K'),
                    "Edit hint ({keys:?}, {desc:?}) in {scope:?} must not advertise no-op J/K reorder"
                );
            }
        }

        // 2. DetailChannel, DetailEffect/Filter, PatternNotes, and Sample expose their real Edit verbs.
        assert!(edit_hints_for_scope(NormalScope::DetailChannel)
            .iter()
            .any(|(k, _)| k.contains('m') && k.contains('s') && k.contains('b')));
        for fx_scope in [NormalScope::DetailEffect, NormalScope::DetailFilterEffect] {
            assert!(edit_hints_for_scope(fx_scope)
                .iter()
                .any(|(k, _)| *k == "m"));
        }
        assert!(edit_hints_for_scope(NormalScope::PatternNotes)
            .iter()
            .any(|(k, _)| k.contains('#')));
        assert!(edit_hints_for_scope(NormalScope::Sample)
            .iter()
            .any(|(k, _)| k.contains('v')));

        // 3. Cross-check HELP_ENTRIES prefixes, chords, and high-drift scope sections against keymap.
        for entry in HELP_ENTRIES {
            for raw_chunk in entry.keys.split(|c: char| c.is_whitespace() || c == '·') {
                let chunk = raw_chunk.trim_matches(|c| matches!(c, '(' | ')' | ','));
                if chunk.is_empty() {
                    continue;
                }
                for tok in chunk.split('/') {
                    let tok = tok.trim();
                    if tok.is_empty() {
                        continue;
                    }
                    // Validate explicit `g<k>` / `t<k>` / `z<k>` two-char workspace prefixes.
                    if tok.chars().count() == 2 {
                        let mut chars = tok.chars();
                        let prefix = chars.next().unwrap();
                        let second = chars.next().unwrap();
                        match prefix {
                            'g' if second.is_ascii_alphabetic() || second == ',' => {
                                assert!(
                                    resolve_go_prefix(KeyCode::Char(second)).is_some(),
                                    "HELP_ENTRIES[{}] advertises unbound Go prefix {tok:?}",
                                    entry.category
                                );
                            }
                            't' if second.is_ascii_alphabetic() => {
                                assert!(
                                    resolve_transport_prefix(KeyCode::Char(second)).is_some(),
                                    "HELP_ENTRIES[{}] advertises unbound Transport prefix {tok:?}",
                                    entry.category
                                );
                            }
                            'z' if matches!(
                                second,
                                'z' | 'p' | 'x' | 'o' | '=' | '-' | '0' | '1'..='4'
                            ) =>
                            {
                                assert!(
                                    resolve_window_prefix(KeyCode::Char(second)).is_some(),
                                    "HELP_ENTRIES[{}] advertises unbound Window prefix {tok:?}",
                                    entry.category
                                );
                            }
                            _ => {}
                        }
                    }
                    // Validate single-key `Ctrl+<k>` and `Ctrl+Shift+<k>` chords (excluding shorthand ranges and text-clear `Ctrl+u`).
                    if tok.starts_with("Ctrl+")
                        && tok != "Ctrl+u"
                        && !tok.contains('−')
                        && !tok.ends_with('+')
                        && tok.chars().filter(|&c| c == '+').count() <= 2
                    {
                        if let Ok(ev) = parse_key_stroke(tok) {
                            let resolved = ChordContext::ALL
                                .iter()
                                .any(|&ctx| resolve_chord_binding(ctx, ev).is_some());
                            assert!(
                                resolved,
                                "HELP_ENTRIES[{}] advertises unbound chord {tok:?}",
                                entry.category
                            );
                        }
                    }
                }
            }
        }

        // 4. Scope-specific drift guardrails in HELP_ENTRIES.
        let entry_by_cat = |cat: &str| {
            HELP_ENTRIES
                .iter()
                .find(|e| e.category == cat)
                .unwrap_or_else(|| panic!("missing HELP_ENTRIES category {cat:?}"))
        };
        let comp = entry_by_cat("COMPOSITION");
        assert!(
            !comp.keys.contains("· b ·") && !comp.summary.contains("b bypasses"),
            "COMPOSITION Help must not advertise unbound 'b' bypass: {} | {}",
            comp.keys,
            comp.summary
        );
        for key in ['d', 'x', 'r', 'v'] {
            assert!(
                resolve_normal_binding(NormalScope::GraphComposition, KeyCode::Char(key)).is_some(),
                "COMPOSITION key {key:?} must resolve in GraphComposition Normal"
            );
        }
        assert_eq!(
            resolve_normal_binding(NormalScope::GraphComposition, KeyCode::Char('b'))
                .map(|b| b.verb),
            Some(NormalVerb::JumpPrev),
            "GraphComposition Normal 'b' is JumpPrev, not bypass"
        );
        assert!(
            resolve_edit_binding(NormalScope::GraphComposition, KeyCode::Char('b')).is_none(),
            "GraphComposition Edit 'b' is unbound"
        );

        let staging = entry_by_cat("STAGING");
        assert!(staging.keys.contains("Enter/f/S"));
        assert!(!staging.keys.contains("Bksp"));

        let settings = entry_by_cat("SETTINGS");
        assert!(settings.keys.contains("r defaults"));
        assert!(settings.keys.contains("Ctrl+s"));
    }
}
