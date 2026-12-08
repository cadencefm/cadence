//! Declarative scoped keybinding and leader chord tables built exclusively on
//! [`ScopedBinding`] and [`PrefixBinding`].

use super::{
    resolve_prefix_binding, resolve_scoped_binding, ChordContext, ChordMod, ChordScope, ChordSpec,
    ChordVerb, ConfirmVerb, EditVerb, FileHubExportVerb, FileHubSaveVerb, GoVerb, HelpVerb,
    InspectVerb, MacrosEditKey, NormalScope, NormalVerb, OverlayModeSet, OverlaySubMode,
    PrefixBinding, ScopeSet, ScopedBinding, SettingsVerb, SongPropsVerb, TransportVerb,
    TutorialVerb, Unscoped, WindowVerb,
};
use crate::arrangement::ArrangeView;
use crate::layout::DeckKind;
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

const fn pbind<V: Copy>(
    key: KeyCode,
    verb: V,
    hint: Option<(&'static str, &'static str)>,
) -> PrefixBinding<V> {
    PrefixBinding { key, verb, hint }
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
// 1. Workspace Normal Mode (`NORMAL_BINDINGS`)
// ============================================================================

pub(crate) const NORMAL_BINDINGS: &[ScopedBinding<ScopeSet, NormalVerb>] = &[
    // Global prefixes, modals, transport & history
    sbind(
        ScopeSet::Global,
        ch('\''),
        NormalVerb::ToggleFromHere,
        false,
    ),
    sbind(ScopeSet::Global, ch('e'), NormalVerb::EnterEdit, false),
    sbind(ScopeSet::Global, ch('&'), NormalVerb::OpenLinksMenu, false),
    sbind(ScopeSet::Global, ch('g'), NormalVerb::EnterGo, false),
    sbind(ScopeSet::Global, ch('t'), NormalVerb::EnterTransport, false),
    sbind(ScopeSet::Global, ch('z'), NormalVerb::EnterWindow, false),
    sbind(ScopeSet::Global, ch(':'), NormalVerb::OpenPalette, false),
    sbind(ScopeSet::Global, ch('?'), NormalVerb::OpenHelp, false),
    sbind(ScopeSet::Global, ch('/'), NormalVerb::OpenSearch, false),
    sbind(ScopeSet::Global, ch(' '), NormalVerb::TogglePlay, false),
    sbind(ScopeSet::Global, ch('u'), NormalVerb::UndoOrPopStaged, true),
    sbind(ScopeSet::Global, ch('U'), NormalVerb::Redo, true),
    sbind(ScopeSet::Global, ch('S'), NormalVerb::ToggleStage, false),
    sbind(
        ScopeSet::Global,
        ch('M'),
        NormalVerb::ToggleMidiLearn,
        false,
    ),
    sbind(
        ScopeSet::Global,
        ch('R'),
        NormalVerb::ToggleMidiRecord,
        false,
    ),
    sbind(ScopeSet::Global, ch('n'), NormalVerb::BeginCreate, false),
    sbind(ScopeSet::Global, ch('B'), NormalVerb::BrowseSamples, false),
    sbind(ScopeSet::Global, ch(';'), NormalVerb::OpenRadial, false),
    sbind(ScopeSet::Global, ch('@'), NormalVerb::RepeatLast, false),
    sbind(
        ScopeSet::Global,
        ch('\\'),
        NormalVerb::ToggleSongLoop,
        false,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::Backspace,
        NormalVerb::BackspaceAction,
        true,
    ),
    // Deck focus & direct open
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
    sbind(
        ScopeSet::Global,
        KeyCode::Enter,
        NormalVerb::OpenCurrent,
        false,
    ),
    // Universal directional & structural navigation
    sbind(ScopeSet::Global, ch('h'), NormalVerb::MoveLeft, true),
    sbind(ScopeSet::Global, KeyCode::Left, NormalVerb::MoveLeft, true),
    sbind(ScopeSet::Global, ch('l'), NormalVerb::MoveRight, true),
    sbind(
        ScopeSet::Global,
        KeyCode::Right,
        NormalVerb::MoveRight,
        true,
    ),
    sbind(ScopeSet::Global, ch('j'), NormalVerb::MoveDown, true),
    sbind(ScopeSet::Global, KeyCode::Down, NormalVerb::MoveDown, true),
    sbind(ScopeSet::Global, ch('k'), NormalVerb::MoveUp, true),
    sbind(ScopeSet::Global, KeyCode::Up, NormalVerb::MoveUp, true),
    sbind(
        ScopeSet::Global,
        KeyCode::PageUp,
        NormalVerb::NavigatePagePrev,
        true,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::PageDown,
        NormalVerb::NavigatePageNext,
        true,
    ),
    sbind(
        ScopeSet::Global,
        ch('0'),
        NormalVerb::NavigateEdgeStart,
        true,
    ),
    sbind(ScopeSet::Global, ch('$'), NormalVerb::NavigateEdgeEnd, true),
    sbind(ScopeSet::Global, ch('G'), NormalVerb::NavigateEdgeEnd, true),
    sbind(
        ScopeSet::Global,
        KeyCode::End,
        NormalVerb::NavigateEdgeEnd,
        true,
    ),
    sbind(ScopeSet::Global, ch('w'), NormalVerb::JumpNext, true),
    sbind(ScopeSet::Global, ch('b'), NormalVerb::JumpPrev, true),
    sbind(ScopeSet::Global, ch('x'), NormalVerb::DeleteOrUnlink, false),
    // Zoomable timelines
    sbind(ScopeSet::Zoomable, ch('='), NormalVerb::ZoomIn, true),
    sbind(ScopeSet::Zoomable, ch('+'), NormalVerb::ZoomIn, true),
    sbind(ScopeSet::Zoomable, ch('-'), NormalVerb::ZoomOut, true),
    // Clipboard canvases
    sbind(ScopeSet::ClipboardCanvas, ch('y'), NormalVerb::Yank, true),
    sbind(
        ScopeSet::ClipboardCanvas,
        ch('p'),
        NormalVerb::PasteAfter,
        false,
    ),
    sbind(
        ScopeSet::ClipboardCanvas,
        ch('P'),
        NormalVerb::PasteBefore,
        false,
    ),
    // Arrange
    sbind(
        ScopeSet::ArrangeAll,
        ch('v'),
        NormalVerb::EnterArrangeViews,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('H'),
        NormalVerb::JumpSectionPrev,
        true,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('L'),
        NormalVerb::JumpSectionNext,
        true,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('d'),
        NormalVerb::DuplicatePlacement,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('r'),
        NormalVerb::EditArrangeTarget,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('X'),
        NormalVerb::DeleteArrangeTarget,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('m'),
        NormalVerb::ToggleLaneMute,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('s'),
        NormalVerb::ToggleLaneSolo,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('f'),
        NormalVerb::ToggleFoldSharedLanes,
        false,
    ),
    sbind(
        ScopeSet::ArrangeAll,
        ch('['),
        NormalVerb::SetLoopStart,
        true,
    ),
    sbind(ScopeSet::ArrangeAll, ch(']'), NormalVerb::SetLoopEnd, true),
    // Pattern + Bank Material
    sbind(ScopeSet::PatternAll, ch('{'), NormalVerb::JumpBarPrev, true),
    sbind(ScopeSet::PatternAll, ch('}'), NormalVerb::JumpBarNext, true),
    sbind(
        ScopeSet::PatternAll,
        ch('i'),
        NormalVerb::EnterStepInsert,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('X'),
        NormalVerb::ClearStepOrDeletePattern,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('d'),
        NormalVerb::DerivePattern,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('r'),
        NormalVerb::EditPattern,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('F'),
        NormalVerb::FreezePattern,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('f'),
        NormalVerb::ForkPattern,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('I'),
        NormalVerb::InspectPattern,
        false,
    ),
    sbind(
        ScopeSet::PatternOrMaterialBank,
        ch('A'),
        NormalVerb::AuditionPattern,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternDerived),
        ch('H'),
        NormalVerb::CyclePatternSourcePrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternDerived),
        ch('L'),
        NormalVerb::CyclePatternSourceNext,
        true,
    ),
    // Mixer & Channel / Effect decks
    sbind(
        ScopeSet::MixerOrChannel,
        ch('C'),
        NormalVerb::ClearChannelMeters,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('c'),
        NormalVerb::CreateChannel,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('f'),
        NormalVerb::CreateEffect,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('a'),
        NormalVerb::OpenMixerAddPicker,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('d'),
        NormalVerb::CreateDuck,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('X'),
        NormalVerb::DeleteChannel,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('m'),
        NormalVerb::ToggleChannelMute,
        false,
    ),
    sbind(
        ScopeSet::MixerOrChannel,
        ch('s'),
        NormalVerb::ToggleChannelSolo,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('H'),
        NormalVerb::MixerPagePrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('L'),
        NormalVerb::MixerPageNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('b'),
        NormalVerb::ToggleMixerInsertBypass,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('v'),
        NormalVerb::MoveMixerInsert,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('o'),
        NormalVerb::OpenSelectedChannel,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('w'),
        NormalVerb::CreateSend,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('r'),
        NormalVerb::RenameMixerTarget,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('b'),
        NormalVerb::ChannelBypassOrJumpPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('r'),
        NormalVerb::RenameChannelTarget,
        false,
    ),
    sbind(
        ScopeSet::EffectOrChannel,
        ch('v'),
        NormalVerb::MoveFocusedEffect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('r'),
        NormalVerb::RenameEffect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('r'),
        NormalVerb::RenameEffect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('X'),
        NormalVerb::DeleteEffect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('X'),
        NormalVerb::DeleteEffect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('m'),
        NormalVerb::ToggleEffectBypass,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('m'),
        NormalVerb::ToggleEffectBypass,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('P'),
        NormalVerb::OpenFilterGrooves,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('f'),
        NormalVerb::ForkFilterGroove,
        false,
    ),
    // Instrument (Rack)
    sbind(
        ScopeSet::InstrumentAll,
        ch('P'),
        NormalVerb::OpenPresetBrowser,
        false,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('H'),
        NormalVerb::RackPrevTab,
        true,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('L'),
        NormalVerb::RackNextTab,
        true,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('A'),
        NormalVerb::RackAudition,
        false,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('o'),
        NormalVerb::RackRouteOutput,
        false,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('X'),
        NormalVerb::RackDeleteInstrument,
        false,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('r'),
        NormalVerb::RackRenameFocused,
        false,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('W'),
        NormalVerb::RackOpenWaveform,
        false,
    ),
    sbind(
        ScopeSet::InstrumentAll,
        ch('p'),
        NormalVerb::RackTogglePin,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch('['),
        NormalVerb::RackPanelPrevPill,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch(']'),
        NormalVerb::RackPanelNextPill,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch('a'),
        NormalVerb::RackAddModule,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('['),
        NormalVerb::RackPatchbayPrevCable,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('b'),
        NormalVerb::RackPatchbayPrevCable,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch(']'),
        NormalVerb::RackPatchbayNextCable,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('w'),
        NormalVerb::RackPatchbayNextCable,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('a'),
        NormalVerb::RackAddModule,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('c'),
        NormalVerb::RackPatchbayConnect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('C'),
        NormalVerb::RackPatchbayEditCableAmount,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentZones),
        ch('a'),
        NormalVerb::RackAddZone,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentZones),
        ch('d'),
        NormalVerb::RackDuplicateZone,
        false,
    ),
    // Take deck
    sbind(
        ScopeSet::Exact(NormalScope::Take),
        ch('v'),
        NormalVerb::TakeToggleVisualMark,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Take),
        ch('X'),
        NormalVerb::TakeDiscard,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Take),
        ch('o'),
        NormalVerb::TakeLoadFile,
        false,
    ),
    // Graph deck
    sbind(
        ScopeSet::GraphAll,
        ch('v'),
        NormalVerb::GraphToggleMode,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('o'),
        NormalVerb::GraphRouteOutput,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('r'),
        NormalVerb::GraphRouteOutput,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('a'),
        NormalVerb::GraphOpenAddPicker,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('s'),
        NormalVerb::CreateSend,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('m'),
        NormalVerb::GraphAddModulation,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('d'),
        NormalVerb::CreateDuck,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphSignal),
        ch('X'),
        NormalVerb::GraphUnlinkAll,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('d'),
        NormalVerb::CompAddTransform,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('r'),
        NormalVerb::CompEditNode,
        false,
    ),
    // Devices deck
    sbind(
        ScopeSet::DevicesAll,
        ch('H'),
        NormalVerb::DevicesPrevTab,
        true,
    ),
    sbind(
        ScopeSet::DevicesAll,
        ch('L'),
        NormalVerb::DevicesNextTab,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesAudio),
        ch('r'),
        NormalVerb::AudioRescanDevices,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('a'),
        NormalVerb::MidiAddMapping,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('p'),
        NormalVerb::MidiCycleProfileNext,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('P'),
        NormalVerb::MidiCycleProfilePrev,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('r'),
        NormalVerb::MidiRescanPorts,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('v'),
        NormalVerb::MidiToggleMappingInvert,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DevicesMidi),
        ch('X'),
        NormalVerb::MidiClearUserMappings,
        false,
    ),
    // Macros deck
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('1'),
        NormalVerb::MacroSelectSlot(0),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('2'),
        NormalVerb::MacroSelectSlot(1),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('3'),
        NormalVerb::MacroSelectSlot(2),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('4'),
        NormalVerb::MacroSelectSlot(3),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('5'),
        NormalVerb::MacroSelectSlot(4),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('6'),
        NormalVerb::MacroSelectSlot(5),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('7'),
        NormalVerb::MacroSelectSlot(6),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('8'),
        NormalVerb::MacroSelectSlot(7),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('a'),
        NormalVerb::MacroAddBinding,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('r'),
        NormalVerb::MacroRename,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('v'),
        NormalVerb::MacroInvertBinding,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('X'),
        NormalVerb::MacroClear,
        false,
    ),
    // Bank deck
    sbind(
        ScopeSet::BankAll,
        ch('v'),
        NormalVerb::BankToggleMode,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('a'),
        NormalVerb::BankAddLaunchOrLane,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('r'),
        NormalVerb::BankEditLaunchable,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('X'),
        NormalVerb::BankDropLaunchable,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('A'),
        NormalVerb::BankAuditionLaunch,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('m'),
        NormalVerb::ToggleLaneMute,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('s'),
        NormalVerb::ToggleLaneSolo,
        false,
    ),
    // Sample deck
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('H'),
        NormalVerb::SampleScrubCoarsePrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('L'),
        NormalVerb::SampleScrubCoarseNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('v'),
        NormalVerb::SampleToggleZeroSnap,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('X'),
        NormalVerb::SampleClearSlices,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('r'),
        NormalVerb::SampleRenameSlice,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('A'),
        NormalVerb::SampleAuditionSlice,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('B'),
        NormalVerb::SampleBrowseAssign,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('E'),
        NormalVerb::SampleOpenEditPicker,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('T'),
        NormalVerb::SampleTrim,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('N'),
        NormalVerb::SampleNormalize,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('K'),
        NormalVerb::SampleSliceToKit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('W'),
        NormalVerb::SampleWriteRiffMetadata,
        false,
    ),
    // Detail::Lane
    sbind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('r'),
        NormalVerb::LaneReplaceOrRename,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('d'),
        NormalVerb::LaneAddTransform,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('b'),
        NormalVerb::ChainBypassOrJumpPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('X'),
        NormalVerb::LaneDelete,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('A'),
        NormalVerb::AuditionLane,
        false,
    ),
    // Detail::Placement
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('r'),
        NormalVerb::PlacementReplace,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('d'),
        NormalVerb::PlacementAddTransform,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('b'),
        NormalVerb::ChainBypassOrJumpPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('v'),
        NormalVerb::PlacementVary,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('f'),
        NormalVerb::PlacementFork,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('o'),
        NormalVerb::PlacementOpenLocal,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('X'),
        NormalVerb::PlacementClearExceptions,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('A'),
        NormalVerb::PlacementAudition,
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
// 2. Workspace In-Place Stage / Compose Edit Mode (`EDIT_BINDINGS`)
// ============================================================================

pub(crate) const EDIT_BINDINGS: &[ScopedBinding<ScopeSet, EditVerb>] = &[
    // Global inside Edit
    sbind(ScopeSet::Global, ch(' '), EditVerb::TogglePlay, false),
    sbind(ScopeSet::Global, ch('u'), EditVerb::UndoOrPopStaged, true),
    sbind(ScopeSet::Global, ch('U'), EditVerb::Redo, true),
    sbind(ScopeSet::Global, ch(';'), EditVerb::OpenRadial, false),
    sbind(ScopeSet::Global, ch('@'), EditVerb::RepeatLast, false),
    sbind(ScopeSet::Global, ch('\''), EditVerb::ToggleFromHere, false),
    sbind(ScopeSet::Global, ch('A'), EditVerb::Audition, false),
    sbind(ScopeSet::Global, ch('M'), EditVerb::ToggleMidiLearn, false),
    sbind(ScopeSet::Global, ch('R'), EditVerb::ToggleMidiRecord, false),
    sbind(
        ScopeSet::Global,
        KeyCode::Tab,
        EditVerb::ExitAndCycleFocusNext,
        true,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::BackTab,
        EditVerb::ExitAndCycleFocusPrev,
        true,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::Enter,
        EditVerb::ExactOrActivate,
        false,
    ),
    sbind(
        ScopeSet::Global,
        KeyCode::Backspace,
        EditVerb::ResetFocused,
        false,
    ),
    // Zoomable timelines
    sbind(ScopeSet::Zoomable, ch('='), EditVerb::ZoomIn, true),
    sbind(ScopeSet::Zoomable, ch('+'), EditVerb::ZoomIn, true),
    sbind(ScopeSet::Zoomable, ch('-'), EditVerb::ZoomOut, true),
    // 1D Control decks
    sbind(
        ScopeSet::ControlEdit,
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::ControlEdit,
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::ControlEdit,
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::ControlEdit,
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::ControlEdit,
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::ControlEdit,
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(ScopeSet::ControlEdit, ch('j'), EditVerb::StepRowNext, true),
    sbind(
        ScopeSet::ControlEdit,
        KeyCode::Down,
        EditVerb::StepRowNext,
        true,
    ),
    sbind(ScopeSet::ControlEdit, ch('k'), EditVerb::StepRowPrev, true),
    sbind(
        ScopeSet::ControlEdit,
        KeyCode::Up,
        EditVerb::StepRowPrev,
        true,
    ),
    sbind(ScopeSet::ControlEdit, ch('J'), EditVerb::ReorderDown, false),
    sbind(ScopeSet::ControlEdit, ch('K'), EditVerb::ReorderUp, false),
    sbind(
        ScopeSet::ControlEdit,
        ch('w'),
        EditVerb::JumpGroupNext,
        true,
    ),
    sbind(
        ScopeSet::ControlEdit,
        ch('b'),
        EditVerb::JumpGroupPrev,
        true,
    ),
    // Inline Stage Sculpt (`DetailInstrumentPanel`, `DetailEffect`, `DetailFilterEffect`):
    // `h/l` steps top parameter pills, `k/j` (fine) & `K/J` (coarse) adjust value up/down,
    // `0`/`Backspace` reset, `=`/`Enter` exact, `{`/`}` reorder pins/fx, `[`/`]` module pill.
    sbind(ScopeSet::StageSculpt, ch('h'), EditVerb::StepRowPrev, true),
    sbind(
        ScopeSet::StageSculpt,
        KeyCode::Left,
        EditVerb::StepRowPrev,
        true,
    ),
    sbind(ScopeSet::StageSculpt, ch('l'), EditVerb::StepRowNext, true),
    sbind(
        ScopeSet::StageSculpt,
        KeyCode::Right,
        EditVerb::StepRowNext,
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('k'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        KeyCode::Up,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('j'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        KeyCode::Down,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('K'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('J'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('0'),
        EditVerb::ResetFocused,
        false,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('='),
        EditVerb::ExactOrActivate,
        false,
    ),
    sbind(ScopeSet::StageSculpt, ch('{'), EditVerb::ReorderUp, false),
    sbind(ScopeSet::StageSculpt, ch('}'), EditVerb::ReorderDown, false),
    sbind(
        ScopeSet::StageSculpt,
        ch('w'),
        EditVerb::JumpGroupNext,
        true,
    ),
    sbind(
        ScopeSet::StageSculpt,
        ch('b'),
        EditVerb::JumpGroupPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch('['),
        EditVerb::RackPanelStepPill(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPanel),
        ch(']'),
        EditVerb::RackPanelStepPill(1),
        true,
    ),
    // Inline Console Mix (`Mixer` & `Macros`):
    // `h/l` switches strips/macros across console, `k/j` (fine) & `K/J` (coarse) ride vertical
    // fader/dial up & down, `0`/`Backspace` unity/default, `=`/`Enter` exact, `[`/`]` step chips.
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('h'),
        EditVerb::MoveChannel(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        KeyCode::Left,
        EditVerb::MoveChannel(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('l'),
        EditVerb::MoveChannel(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        KeyCode::Right,
        EditVerb::MoveChannel(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('H'),
        EditVerb::MoveChannel(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('L'),
        EditVerb::MoveChannel(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('k'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        KeyCode::Up,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('j'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        KeyCode::Down,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('K'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('J'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('0'),
        EditVerb::ResetFocused,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('='),
        EditVerb::ExactOrActivate,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('['),
        EditVerb::StepRowPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch(']'),
        EditVerb::StepRowNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('{'),
        EditVerb::ReorderUp,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('}'),
        EditVerb::ReorderDown,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('s'),
        EditVerb::ToggleSolo,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Mixer),
        ch('b'),
        EditVerb::ToggleInsertBypass,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('h'),
        EditVerb::MacrosAxis(MacrosEditKey::LeftFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        KeyCode::Left,
        EditVerb::MacrosAxis(MacrosEditKey::LeftFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('l'),
        EditVerb::MacrosAxis(MacrosEditKey::RightFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        KeyCode::Right,
        EditVerb::MacrosAxis(MacrosEditKey::RightFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('H'),
        EditVerb::MacrosAxis(MacrosEditKey::LeftCoarse),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('L'),
        EditVerb::MacrosAxis(MacrosEditKey::RightCoarse),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('j'),
        EditVerb::MacrosAxis(MacrosEditKey::DownFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        KeyCode::Down,
        EditVerb::MacrosAxis(MacrosEditKey::DownFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('k'),
        EditVerb::MacrosAxis(MacrosEditKey::UpFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        KeyCode::Up,
        EditVerb::MacrosAxis(MacrosEditKey::UpFine),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('J'),
        EditVerb::MacrosAxis(MacrosEditKey::DownCoarse),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('K'),
        EditVerb::MacrosAxis(MacrosEditKey::UpCoarse),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('['),
        EditVerb::MacrosAxis(MacrosEditKey::StepBindingPrev),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch(']'),
        EditVerb::MacrosAxis(MacrosEditKey::StepBindingNext),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('0'),
        EditVerb::ResetFocused,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('='),
        EditVerb::ExactOrActivate,
        false,
    ),
    // Detail::Channel / Placement / Lane / Effect specifics inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('s'),
        EditVerb::ToggleSolo,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailChannel),
        ch('b'),
        EditVerb::ChannelBypassOrJumpPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailPlacement),
        ch('b'),
        EditVerb::ChainBypassOrJumpPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailLane),
        ch('b'),
        EditVerb::ChainBypassOrJumpPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailEffect),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailFilterEffect),
        ch('m'),
        EditVerb::ToggleMute,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('v'),
        EditVerb::InvertMacroRange,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('1'),
        EditVerb::MacroSelectSlot(0),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('2'),
        EditVerb::MacroSelectSlot(1),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('3'),
        EditVerb::MacroSelectSlot(2),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('4'),
        EditVerb::MacroSelectSlot(3),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('5'),
        EditVerb::MacroSelectSlot(4),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('6'),
        EditVerb::MacroSelectSlot(5),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('7'),
        EditVerb::MacroSelectSlot(6),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Macros),
        ch('8'),
        EditVerb::MacroSelectSlot(7),
        false,
    ),
    // Sample deck specifics inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('['),
        EditVerb::SampleCropStart,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch(']'),
        EditVerb::SampleCropEnd,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('{'),
        EditVerb::SampleLoopStart,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('}'),
        EditVerb::SampleLoopEnd,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('m'),
        EditVerb::SampleCycleLoopMode,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('v'),
        EditVerb::SampleToggleSnap,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('s'),
        EditVerb::SampleSplit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('x'),
        EditVerb::SampleDeleteSlice,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('X'),
        EditVerb::SampleClearSlices,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('d'),
        EditVerb::SampleAutoSlice,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::Sample),
        ch('D'),
        EditVerb::SampleGridSlice,
        false,
    ),
    // Rack Patchbay inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('j'),
        EditVerb::CycleCableNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Down,
        EditVerb::CycleCableNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('w'),
        EditVerb::CycleCableNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('k'),
        EditVerb::CycleCablePrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        KeyCode::Up,
        EditVerb::CycleCablePrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('b'),
        EditVerb::CycleCablePrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('c'),
        EditVerb::PatchbayConnect,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('x'),
        EditVerb::PatchbayCut,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::DetailInstrumentPatchbay),
        ch('p'),
        EditVerb::PatchbayPin,
        false,
    ),
    // Arrange Placements inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('h'),
        EditVerb::MovePlacementHoriz {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Left,
        EditVerb::MovePlacementHoriz {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('l'),
        EditVerb::MovePlacementHoriz {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Right,
        EditVerb::MovePlacementHoriz {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('H'),
        EditVerb::MovePlacementHoriz {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('L'),
        EditVerb::MovePlacementHoriz {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('j'),
        EditVerb::MovePlacementLaneOrReorder(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Down,
        EditVerb::MovePlacementLaneOrReorder(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('k'),
        EditVerb::MovePlacementLaneOrReorder(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        KeyCode::Up,
        EditVerb::MovePlacementLaneOrReorder(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch(','),
        EditVerb::ResizePlacement {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('.'),
        EditVerb::ResizePlacement {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('<'),
        EditVerb::ResizePlacement {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('>'),
        EditVerb::ResizePlacement {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('d'),
        EditVerb::DuplicatePlacement,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('x'),
        EditVerb::DeletePlacement,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('r'),
        EditVerb::EditArrangeTarget,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('o'),
        EditVerb::TogglePlacementScope,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('s'),
        EditVerb::SilenceLaneAtCursor,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('c'),
        EditVerb::CaptureIntoSection,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('D'),
        EditVerb::DetachSectionAtCursor,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::ArrangePlacements),
        ch('w'),
        EditVerb::WrapPlacementChain,
        false,
    ),
    // Pattern Notes (`Phrase Bloom` Compose Halo + in-place note sculpting inside Edit)
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('u'),
        EditVerb::ComposePetal('u'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('i'),
        EditVerb::ComposePetal('i'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('o'),
        EditVerb::ComposePetal('o'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('p'),
        EditVerb::ComposePetal('p'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('y'),
        EditVerb::ComposePetal('y'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('m'),
        EditVerb::ComposePetal('m'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('n'),
        EditVerb::ComposePetal('n'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('b'),
        EditVerb::ComposePetal('b'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('r'),
        EditVerb::ComposePetal('r'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('1'),
        EditVerb::ComposeDuration('1'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('2'),
        EditVerb::ComposeDuration('2'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('3'),
        EditVerb::ComposeDuration('3'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('4'),
        EditVerb::ComposeDuration('4'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('.'),
        EditVerb::ComposeDuration('.'),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('/'),
        EditVerb::ComposeToggleTupletPrompt,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('='),
        EditVerb::ComposeTieMerge,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('c'),
        EditVerb::ComposeCycleVoicing,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('P'),
        EditVerb::ComposeTonnetz(cadence_core::music::NeoRiemannianOp::Parallel),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('L'),
        EditVerb::ComposeTonnetz(cadence_core::music::NeoRiemannianOp::Leittonwechsel),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('R'),
        EditVerb::ComposeTonnetz(cadence_core::music::NeoRiemannianOp::Relative),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('G'),
        EditVerb::TogglePatternGhosts,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('j'),
        EditVerb::EditNotePitch {
            direction: -1,
            octave: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Down,
        EditVerb::EditNotePitch {
            direction: -1,
            octave: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('k'),
        EditVerb::EditNotePitch {
            direction: 1,
            octave: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Up,
        EditVerb::EditNotePitch {
            direction: 1,
            octave: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('J'),
        EditVerb::EditNotePitch {
            direction: -1,
            octave: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('K'),
        EditVerb::EditNotePitch {
            direction: 1,
            octave: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('h'),
        EditVerb::EditNoteGate {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Left,
        EditVerb::EditNoteGate {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('l'),
        EditVerb::EditNoteGate {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        KeyCode::Right,
        EditVerb::EditNoteGate {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('H'),
        EditVerb::EditNoteGate {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch(','),
        EditVerb::EditNoteVelocity {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('<'),
        EditVerb::EditNoteVelocity {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('>'),
        EditVerb::EditNoteVelocity {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('['),
        EditVerb::EditAccidental(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch(']'),
        EditVerb::EditAccidental(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('#'),
        EditVerb::EditAccidental(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('C'),
        EditVerb::CycleStepCondition(1),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('t'),
        EditVerb::EditNoteRetrigger(1),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('T'),
        EditVerb::EditNoteRetrigger(-1),
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('O'),
        EditVerb::AddSubStepEvent,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('s'),
        EditVerb::SubdivideStep,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('('),
        EditVerb::EditNoteOffset {
            direction: -1,
            grid: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch(')'),
        EditVerb::EditNoteOffset {
            direction: 1,
            grid: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('N'),
        EditVerb::EditNoteOffset {
            direction: -1,
            grid: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('v'),
        EditVerb::StepNoteVoice(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('V'),
        EditVerb::StepNoteVoice(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('x'),
        EditVerb::DeleteSelectedVoice,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('X'),
        EditVerb::ClearCurrentStep,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternNotes),
        ch('I'),
        EditVerb::SwitchToStepInsert,
        false,
    ),
    // Pattern Values sculpting inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('j'),
        EditVerb::EditValue {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Down,
        EditVerb::EditValue {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('k'),
        EditVerb::EditValue {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Up,
        EditVerb::EditValue {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('J'),
        EditVerb::EditValue {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('K'),
        EditVerb::EditValue {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('h'),
        EditVerb::SlideValuePoint {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Left,
        EditVerb::SlideValuePoint {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('l'),
        EditVerb::SlideValuePoint {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        KeyCode::Right,
        EditVerb::SlideValuePoint {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('H'),
        EditVerb::SlideValuePoint {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('L'),
        EditVerb::SlideValuePoint {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch(','),
        EditVerb::EditValue {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('.'),
        EditVerb::EditValue {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('<'),
        EditVerb::EditValue {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('>'),
        EditVerb::EditValue {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('m'),
        EditVerb::BeginValueMode,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternValues),
        ch('x'),
        EditVerb::DeleteValuePoint,
        false,
    ),
    // Pattern Rhythm inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('h'),
        EditVerb::StepPatternCursor(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Left,
        EditVerb::StepPatternCursor(-1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('l'),
        EditVerb::StepPatternCursor(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Right,
        EditVerb::StepPatternCursor(1),
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('j'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Down,
        EditVerb::ToggleRhythmHit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('k'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        KeyCode::Up,
        EditVerb::ToggleRhythmHit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('m'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::PatternRhythm),
        ch('x'),
        EditVerb::ToggleRhythmHit,
        false,
    ),
    // Derived / Generator Pattern parameter sculpting inside Edit
    sbind(
        ScopeSet::PatternParamEdit,
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::PatternParamEdit,
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::PatternParamEdit,
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::PatternParamEdit,
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::PatternParamEdit,
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::PatternParamEdit,
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::PatternParamEdit,
        ch('r'),
        EditVerb::EditPatternDef,
        false,
    ),
    // Shared Pattern bar/event stepping inside Edit
    sbind(ScopeSet::PatternAll, ch('w'), EditVerb::JumpEventNext, true),
    sbind(ScopeSet::PatternAll, ch('b'), EditVerb::JumpEventPrev, true),
    sbind(ScopeSet::PatternAll, ch('{'), EditVerb::JumpBarPrev, true),
    sbind(ScopeSet::PatternAll, ch('}'), EditVerb::JumpBarNext, true),
    // Composition Graph inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('h'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Left,
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('l'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Right,
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('H'),
        EditVerb::AdjustScalar {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('L'),
        EditVerb::AdjustScalar {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('j'),
        EditVerb::StepRowNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Down,
        EditVerb::StepRowNext,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('k'),
        EditVerb::StepRowPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        KeyCode::Up,
        EditVerb::StepRowPrev,
        true,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('d'),
        EditVerb::CompAddTransform,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('x'),
        EditVerb::CompRemoveTransform,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::GraphComposition),
        ch('r'),
        EditVerb::CompEditNode,
        false,
    ),
    // Bank Launch lane reordering inside Edit
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('j'),
        EditVerb::ReorderDown,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        KeyCode::Down,
        EditVerb::ReorderDown,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('J'),
        EditVerb::ReorderDown,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('k'),
        EditVerb::ReorderUp,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        KeyCode::Up,
        EditVerb::ReorderUp,
        false,
    ),
    sbind(
        ScopeSet::Exact(NormalScope::BankLaunch),
        ch('K'),
        EditVerb::ReorderUp,
        false,
    ),
];

pub(crate) fn resolve_edit_binding(
    scope: NormalScope,
    code: KeyCode,
) -> Option<&'static ScopedBinding<ScopeSet, EditVerb>> {
    resolve_scoped_binding(EDIT_BINDINGS, scope, code)
}

// ============================================================================
// 3. Global `Ctrl` & `Ctrl+Shift` Chords (`CHORD_BINDINGS`)
// ============================================================================

pub(crate) const CHORD_BINDINGS: &[ScopedBinding<ChordSpec, ChordVerb>] = &[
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
// 4. Modal Sheet & Dialog Tables (all using generic `ScopedBinding`)
// ============================================================================

pub(crate) const HELP_BINDINGS: &[ScopedBinding<Unscoped, HelpVerb>] = &[
    ubind(ch('?'), HelpVerb::Close, false),
    ubind(ch('/'), HelpVerb::StartSearch, false),
    ubind(ch('h'), HelpVerb::PrevTab, true),
    ubind(ch('H'), HelpVerb::PrevTab, true),
    ubind(KeyCode::Left, HelpVerb::PrevTab, true),
    ubind(KeyCode::BackTab, HelpVerb::PrevTab, true),
    ubind(ch('l'), HelpVerb::NextTab, true),
    ubind(ch('L'), HelpVerb::NextTab, true),
    ubind(KeyCode::Right, HelpVerb::NextTab, true),
    ubind(KeyCode::Tab, HelpVerb::NextTab, true),
    ubind(ch(' '), HelpVerb::TogglePlay, false),
    ubind(ch('j'), HelpVerb::ScrollDown, true),
    ubind(KeyCode::Down, HelpVerb::ScrollDown, true),
    ubind(ch('k'), HelpVerb::ScrollUp, true),
    ubind(KeyCode::Up, HelpVerb::ScrollUp, true),
    ubind(ch('0'), HelpVerb::ScrollTop, true),
    ubind(ch('$'), HelpVerb::ScrollBottom, true),
    ubind(ch('G'), HelpVerb::ScrollBottom, true),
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
) -> Option<&'static ScopedBinding<OverlayModeSet, SettingsVerb>> {
    resolve_scoped_binding(SETTINGS_BINDINGS, mode, code)
}

pub(crate) const SONG_PROPS_BINDINGS: &[ScopedBinding<OverlayModeSet, SongPropsVerb>] = &[
    sbind(OverlayModeSet::Both, ch('u'), SongPropsVerb::Undo, false),
    sbind(OverlayModeSet::Both, ch('U'), SongPropsVerb::Redo, false),
    sbind(OverlayModeSet::Both, ch('j'), SongPropsVerb::NextRow, true),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        SongPropsVerb::NextRow,
        true,
    ),
    sbind(OverlayModeSet::Both, ch('k'), SongPropsVerb::PrevRow, true),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Up,
        SongPropsVerb::PrevRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('w'),
        SongPropsVerb::NextGroup,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('b'),
        SongPropsVerb::PrevGroup,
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
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('e'),
        SongPropsVerb::EnterEdit,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('0'),
        SongPropsVerb::FirstRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('$'),
        SongPropsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('G'),
        SongPropsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::End,
        SongPropsVerb::LastRow,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::PageUp,
        SongPropsVerb::PageUp,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::PageDown,
        SongPropsVerb::PageDown,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('h'),
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Left,
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('l'),
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Right,
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: false,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('H'),
        SongPropsVerb::Adjust {
            direction: -1,
            coarse: true,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('L'),
        SongPropsVerb::Adjust {
            direction: 1,
            coarse: true,
        },
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Backspace,
        SongPropsVerb::ResetRow,
        false,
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
    ubind(ch('j'), InspectVerb::ScrollDown, true),
    ubind(KeyCode::Down, InspectVerb::ScrollDown, true),
    ubind(ch('k'), InspectVerb::ScrollUp, true),
    ubind(KeyCode::Up, InspectVerb::ScrollUp, true),
    ubind(ch('0'), InspectVerb::ScrollTop, true),
    ubind(ch('$'), InspectVerb::ScrollBottom, true),
    ubind(ch('G'), InspectVerb::ScrollBottom, true),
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
    ubind(ch('j'), TutorialVerb::NextLesson, true),
    ubind(KeyCode::Down, TutorialVerb::NextLesson, true),
    ubind(ch('k'), TutorialVerb::PrevLesson, true),
    ubind(KeyCode::Up, TutorialVerb::PrevLesson, true),
    ubind(KeyCode::Enter, TutorialVerb::TryCommand, false),
];

pub(crate) fn resolve_tutorial_binding(
    code: KeyCode,
) -> Option<&'static ScopedBinding<Unscoped, TutorialVerb>> {
    resolve_scoped_binding(TUTORIAL_BINDINGS, (), code)
}

pub(crate) const FILE_HUB_SAVE_BINDINGS: &[ScopedBinding<Unscoped, FileHubSaveVerb>] = &[
    ubind(ch('h'), FileHubSaveVerb::PrevTab, true),
    ubind(KeyCode::Left, FileHubSaveVerb::PrevTab, true),
    ubind(ch('l'), FileHubSaveVerb::NextTab, true),
    ubind(KeyCode::Right, FileHubSaveVerb::NextTab, true),
    ubind(ch('j'), FileHubSaveVerb::NextRow, true),
    ubind(KeyCode::Down, FileHubSaveVerb::NextRow, true),
    ubind(ch('k'), FileHubSaveVerb::PrevRow, true),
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
        ch('j'),
        FileHubExportVerb::NextRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        KeyCode::Down,
        FileHubExportVerb::NextRow,
        true,
    ),
    sbind(
        OverlayModeSet::Both,
        ch('k'),
        FileHubExportVerb::PrevRow,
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
        KeyCode::Enter,
        FileHubExportVerb::ActivateOrRender,
        false,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('h'),
        FileHubExportVerb::PrevTab,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        KeyCode::Left,
        FileHubExportVerb::PrevTab,
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Browse),
        ch('l'),
        FileHubExportVerb::NextTab,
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
        ch('h'),
        FileHubExportVerb::AdjustOption(-1),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        KeyCode::Left,
        FileHubExportVerb::AdjustOption(-1),
        true,
    ),
    sbind(
        OverlayModeSet::Exact(OverlaySubMode::Edit),
        ch('l'),
        FileHubExportVerb::AdjustOption(1),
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

// ============================================================================
// 5. Global Leader Radial Chords (`g`, `t`, `z`, `v`, all using `PrefixBinding`)
// ============================================================================

pub(crate) const GO_PREFIX_BINDINGS: &[PrefixBinding<GoVerb>] = &[
    pbind(
        ch('a'),
        GoVerb::Deck(DeckKind::Arrange),
        Some(("a", "Arrange")),
    ),
    pbind(ch('b'), GoVerb::Deck(DeckKind::Bank), Some(("b", "Bank"))),
    pbind(
        ch('p'),
        GoVerb::Deck(DeckKind::Pattern),
        Some(("p", "Pattern")),
    ),
    pbind(
        ch('w'),
        GoVerb::Deck(DeckKind::Sample),
        Some(("w", "Sample/Wave")),
    ),
    pbind(ch('m'), GoVerb::Deck(DeckKind::Mixer), Some(("m", "Mixer"))),
    pbind(ch('t'), GoVerb::Deck(DeckKind::Take), Some(("t", "Take"))),
    pbind(ch('G'), GoVerb::Deck(DeckKind::Graph), Some(("G", "Graph"))),
    pbind(
        ch('d'),
        GoVerb::Deck(DeckKind::Midi),
        Some(("d", "Devices")),
    ),
    pbind(
        ch('k'),
        GoVerb::Deck(DeckKind::Macros),
        Some(("k", "Macros")),
    ),
    pbind(ch('f'), GoVerb::FileHub, Some(("f", "Files"))),
    pbind(ch('l'), GoVerb::LinksMenu, Some(("l", "Links"))),
    pbind(
        ch('i'),
        GoVerb::Deck(DeckKind::Instrument),
        Some(("i", "Instrument")),
    ),
    pbind(ch('j'), GoVerb::EnterJam, Some(("j", "Jam"))),
    pbind(
        ch('s'),
        GoVerb::FollowSource,
        Some(("s/S", "Source/Samples")),
    ),
    pbind(ch('S'), GoVerb::BrowseSamples, None),
    pbind(
        ch('o'),
        GoVerb::Deck(DeckKind::Output),
        Some(("o", "Output")),
    ),
    pbind(ch('P'), GoVerb::SongProperties, Some(("P", "Song Props"))),
    pbind(ch(','), GoVerb::Settings, Some((",", "Settings"))),
    pbind(ch('g'), GoVerb::EdgeStart, None),
    pbind(ch('e'), GoVerb::EdgeEnd, None),
];

pub(crate) fn resolve_go_prefix(code: KeyCode) -> Option<GoVerb> {
    resolve_prefix_binding(GO_PREFIX_BINDINGS, code)
}

pub(crate) const TRANSPORT_PREFIX_BINDINGS: &[PrefixBinding<TransportVerb>] = &[
    pbind(ch('f'), TransportVerb::ToggleFollow, Some(("f", "follow"))),
    pbind(ch('g'), TransportVerb::CueBar, Some(("g", "cue bar"))),
    pbind(
        ch('l'),
        TransportVerb::LoopSection,
        Some(("l", "loop section")),
    ),
    pbind(ch('x'), TransportVerb::ClearLoop, Some(("x", "clear loop"))),
    pbind(
        ch('X'),
        TransportVerb::CancelAllPending,
        Some(("X", "cancel all")),
    ),
    pbind(
        ch('q'),
        TransportVerb::CycleLaunchBoundary,
        Some(("q/Q", "quantize/cycle")),
    ),
    pbind(ch('Q'), TransportVerb::OpenCyclePicker, None),
    pbind(
        ch('E'),
        TransportVerb::ToggleEditTiming,
        Some(("E", "edit timing")),
    ),
    pbind(
        ch('e'),
        TransportVerb::CycleEndRule,
        Some(("e", "end rule")),
    ),
    pbind(ch('s'), TransportVerb::Stop, Some(("s", "stop"))),
    pbind(
        ch('r'),
        TransportVerb::ToggleTakeArmed,
        Some(("r", "arm take")),
    ),
    pbind(
        ch('R'),
        TransportVerb::RestartLoop,
        Some(("R", "restart loop")),
    ),
    pbind(
        ch('a'),
        TransportVerb::ToggleAudioRecord,
        Some(("a/A", "rec audio/dialog")),
    ),
    pbind(ch('A'), TransportVerb::OpenRecordDialog, None),
    pbind(
        ch('i'),
        TransportVerb::CycleInputMonitor,
        Some(("i", "input monitor")),
    ),
    pbind(
        ch('c'),
        TransportVerb::CueCursor,
        Some(("c/p", "cue/play cursor")),
    ),
    pbind(ch('p'), TransportVerb::PlayCursor, None),
    pbind(
        ch('C'),
        TransportVerb::ClearMeters,
        Some(("C", "clear clips")),
    ),
    pbind(
        ch('b'),
        TransportVerb::OpenBounceDialog,
        Some(("b", "bounce")),
    ),
];

pub(crate) fn resolve_transport_prefix(code: KeyCode) -> Option<TransportVerb> {
    resolve_prefix_binding(TRANSPORT_PREFIX_BINDINGS, code)
}

pub(crate) const WINDOW_PREFIX_BINDINGS: &[PrefixBinding<WindowVerb>] = &[
    pbind(ch('z'), WindowVerb::ZoomActive, Some(("z", "zoom deck"))),
    pbind(
        ch('='),
        WindowVerb::ZoomViewIn,
        Some(("=/-/0", "zoom view")),
    ),
    pbind(ch('+'), WindowVerb::ZoomViewIn, None),
    pbind(ch('-'), WindowVerb::ZoomViewOut, None),
    pbind(ch('0'), WindowVerb::ZoomViewReset, None),
    pbind(
        ch('1'),
        WindowVerb::LayoutPreset(1),
        Some(("1–4", "layout preset")),
    ),
    pbind(ch('2'), WindowVerb::LayoutPreset(2), None),
    pbind(ch('3'), WindowVerb::LayoutPreset(3), None),
    pbind(ch('4'), WindowVerb::LayoutPreset(4), None),
    pbind(ch('p'), WindowVerb::TogglePin, Some(("p", "pin/unpin"))),
    pbind(ch('x'), WindowVerb::CloseDeck, Some(("x", "close"))),
    pbind(ch('o'), WindowVerb::OnlyDeck, Some(("o", "close others"))),
    pbind(ch('h'), WindowVerb::FocusLeft, Some(("hjkl", "focus deck"))),
    pbind(ch('j'), WindowVerb::FocusDown, None),
    pbind(ch('k'), WindowVerb::FocusUp, None),
    pbind(ch('l'), WindowVerb::FocusRight, None),
    pbind(ch('w'), WindowVerb::CycleFocus, Some(("w", "next"))),
    pbind(KeyCode::Tab, WindowVerb::CycleFocus, None),
];

pub(crate) fn resolve_window_prefix(code: KeyCode) -> Option<WindowVerb> {
    resolve_prefix_binding(WINDOW_PREFIX_BINDINGS, code)
}

pub(crate) const ARRANGE_VIEWS_PREFIX_BINDINGS: &[PrefixBinding<Option<ArrangeView>>] = &[
    pbind(
        ch('p'),
        Some(ArrangeView::Placements),
        Some(("p", "placements")),
    ),
    pbind(
        ch('o'),
        Some(ArrangeView::Overview),
        Some(("o", "evaluated overview")),
    ),
    pbind(ch('r'), Some(ArrangeView::Roll), Some(("r", "lane roll"))),
    pbind(KeyCode::Enter, None, None),
];

pub(crate) fn resolve_arrange_views_prefix(
    code: KeyCode,
    current: ArrangeView,
) -> Option<ArrangeView> {
    resolve_prefix_binding(ARRANGE_VIEWS_PREFIX_BINDINGS, code).map(|v| v.unwrap_or(current))
}
