//! Anchored rectangular contextual & sculpt menu engine (`Mode::ContextMenu`).
//!
//! Provides symmetric keyboard-first (`;` + 1-char mnemonics + `j`/`k`/`h`/`l` + `>` sub-menus,
//! plus inline horizontal parameter scrub bars) and pointer (right-click / hover / click /
//! drag-to-scrub) workflows across every workspace deck and domain entity.
use crate::document::CoalesceKey;
use crate::drafts::{Draft, WorkflowKind};
use crate::layout::DeckKind;
use crate::sample_deck::{active_slice_index_for_cursor, effective_sampler_bounds};
use crate::{
    Action, ActiveModal, App, BankMode, BounceScope, ChainSite, Detail, GraphMode, KeyCode,
    KeyEvent, KeyEventKind, KeyModifiers, MixerSlot, Mode, Outcome, RackTab, SampleEditOp,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::{
    Edit, Id, Node, NodeBody, NodeType, TransformOp, ValuePoint, ValueUnit, MAX_BARS,
    MAX_LITERAL_STEPS,
};
use cadence_core::midi_map::MidiTarget;
use cadence_core::mixer::{ChannelKind, ChannelParam, ChannelRef, EffectKind, EffectKindTag};
use cadence_core::music::{NoteEvent, Pitch};
use cadence_core::params::{ConductorSlotParam, InstrumentParam, ParamAddress, VoiceSlotParam};
use cadence_core::rack::{ModuleKindTag, PanelPin, RackParam, ZoneParam};

/// Keys reserved for vertical cursor movement (`j`/`k`), horizontal scrubbing or sub-menu
/// traversal (`h`/`l`, `H`/`L`), toggle/close (`;`), and activate (`Space`).
/// Never valid as 1-char mnemonic tags inside any [`ContextMenuPage`].
pub const RESERVED_NAV_TAGS: [char; 4] = ['j', 'k', 'h', 'l'];

/// True when `tag` is safe to assign as a 1-char mnemonic inside a [`ContextMenuPage`].
pub const fn is_safe_mnemonic(tag: char) -> bool {
    !matches!(
        tag,
        'j' | 'k' | 'h' | 'l' | 'J' | 'K' | 'H' | 'L' | ';' | ' '
    ) && !tag.is_control()
}

/// Ordered pool of safe single-character mnemonics for dynamically generated `ParamBar` lists
/// (digits `1`–`9`, `0`, followed by safe lowercase letters excluding `h`/`j`/`k`/`l`).
const DYNAMIC_PARAM_TAGS: &[char] = &[
    '1', '2', '3', '4', '5', '6', '7', '8', '9', '0', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'i', 'm',
    'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

/// Fine normalized scrub delta used by `Alt+h`/`Alt+l` (`Alt+Left`/`Alt+Right`) on continuous
/// inline parameter bars.
const FINE_SCRUB_NORM_STEP: f32 = 0.005;

/// Validated 1-character mnemonic tag enforcing the [`RESERVED_NAV_TAGS`] invariant at
/// construction time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SafeTag(char);

impl SafeTag {
    /// Construct a validated mnemonic tag, returning `None` for reserved navigation/control keys.
    pub const fn new(c: char) -> Option<Self> {
        if is_safe_mnemonic(c) {
            Some(Self(c))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_char(self) -> char {
        self.0
    }
}

/// How the active context menu was summoned (controls viewport anchoring in the renderer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContextMenuOrigin {
    /// Summoned from the keyboard (`;`); renderer anchors inside the upper-center viewport.
    Keyboard,
    /// Summoned by pointer right-click at logical viewport coordinates `(x, y)`.
    Pointer { x: f32, y: f32 },
}

/// Authoritative domain entity targeted by an open contextual menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuTarget {
    ArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    ArrangeLane {
        lane_id: Id,
    },
    ArrangeSection {
        instance_id: Id,
    },
    PatternStep {
        node_id: Id,
        step: usize,
    },
    RackModule {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    RackCable {
        instrument_id: Id,
        zone_id: u16,
        cable_id: u16,
    },
    RackZone {
        instrument_id: Id,
        zone_id: u16,
    },
    Effect {
        channel: ChannelRef,
        device_id: Id,
    },
    MixerChannel {
        channel: ChannelRef,
    },
    Sample {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: Option<usize>,
    },
    Bank {
        lane_idx: usize,
        slot_idx: Option<usize>,
    },
    GraphNode {
        is_composition: bool,
        col: usize,
        row: usize,
    },
    MacroSlot {
        index: u8,
    },
    DeckGeneric {
        deck: DeckKind,
    },
}

/// One-click / one-key wrap transform presets offered on Arrange placements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementQuickWrap {
    TransposeUpOctave,
    TransposeDownOctave,
    Reverse,
    Swing,
    Chance,
    RatchetDouble,
}

/// One-click / one-key in-place transforms offered inside the Pattern context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternQuickTransform {
    Transpose(i8),
    Reverse,
    Invert,
    DoubleLength,
    HalveLength,
}

/// Executable semantic action attached to a [`ContextMenuEntryKind::Action`] row.
#[derive(Clone, Debug, PartialEq)]
pub enum ContextMenuCommand {
    // ── Arrange Placement ──
    OpenArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    InspectPlacement {
        placement_id: Id,
    },
    WrapPlacement {
        placement_id: Id,
        wrap: PlacementQuickWrap,
    },
    OpenWrapPlacementForm {
        placement_id: Id,
    },
    ForkPlacement {
        placement_id: Id,
    },
    DuplicatePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    BounceLane {
        lane_id: Id,
    },
    DeletePlacement {
        placement_id: Id,
    },

    // ── Arrange Lane ──
    ToggleLaneMute {
        lane_id: Id,
    },
    ToggleLaneSolo {
        lane_id: Id,
    },
    AuditionLane {
        lane_id: Id,
    },
    OpenInstrument {
        instrument_id: Id,
    },
    RenameLane {
        lane_id: Id,
    },
    DeleteLane {
        lane_id: Id,
    },

    // ── Arrange Section ──
    EditSection {
        section_id: Id,
    },
    DuplicateSection {
        instance_id: Id,
    },
    DeleteSection {
        section_id: Id,
    },

    // ── Pattern ──
    EnterEditMode,
    PatternTransform {
        node_id: Id,
        op: PatternQuickTransform,
    },
    DerivePattern {
        node_id: Id,
    },
    ForkNode {
        node_id: Id,
    },
    AuditionNode {
        node_id: Id,
    },

    // ── Rack Module / Cable / Zone ──
    RackAddModule {
        instrument_id: Id,
        zone_id: u16,
        kind: ModuleKindTag,
    },
    RackTogglePinModule {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    MidiLearnParam {
        address: ParamAddress,
    },
    OpenPresetBrowser {
        instrument_id: Id,
    },
    AuditionInstrument {
        instrument_id: Id,
    },
    RackRemoveModule {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    RackDisconnectCable {
        instrument_id: Id,
        zone_id: u16,
        cable_id: u16,
    },
    RackAddZone {
        instrument_id: Id,
    },
    BrowseSamples,
    RackOpenWaveform {
        instrument_id: Id,
    },
    RackDeleteZone {
        instrument_id: Id,
        zone_id: u16,
    },

    // ── Effect ──
    ToggleEffectBypass {
        device_id: Id,
    },
    OpenGrooveBrowser {
        device_id: Id,
    },
    AddEffect {
        channel: ChannelRef,
        kind: EffectKindTag,
    },
    DeleteEffect {
        device_id: Id,
    },

    // ── Mixer Channel ──
    ToggleChannelMute {
        channel: ChannelRef,
    },
    ToggleChannelSolo {
        channel: ChannelRef,
    },
    CreateSend {
        channel: ChannelRef,
    },
    RouteChannel {
        channel: Id,
    },
    ClearChannelMeters {
        channel: ChannelRef,
    },
    DeleteChannel {
        channel: Id,
    },

    // ── Sample Deck ──
    SampleAudition {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleDetectTransients {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleEqualGridSlice {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleProcess {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
        op: SampleEditOp,
    },
    SampleBuildPadKit {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleWriteRiff {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleBrowseAssign,

    // ── Bank ──
    BankOpenPattern {
        lane_idx: usize,
        slot_idx: Option<usize>,
    },
    BankToggleLaneMute {
        lane_idx: usize,
    },
    BankToggleLaneSolo {
        lane_idx: usize,
    },
    BankAudition {
        lane_idx: usize,
        slot_idx: Option<usize>,
    },

    // ── Graph ──
    GraphOpenNode {
        is_composition: bool,
        col: usize,
        row: usize,
    },
    GraphToggleBypass {
        is_composition: bool,
        col: usize,
        row: usize,
    },

    // ── Macros ──
    RenameMacro {
        index: u8,
    },
    MacroAddBinding {
        index: u8,
    },
    MidiLearnMacro {
        index: u8,
    },
    ClearMacro {
        index: u8,
    },

    // ── Shared / Generic ──
    ResetDeckZoom {
        deck: DeckKind,
    },
    ToggleDeckZoom,
    OpenPalette,
    OpenHelp,
}

/// Interactive row payload inside a [`ContextMenuPage`].
#[derive(Clone, Debug, PartialEq)]
pub enum ContextMenuEntryKind {
    Action {
        command: ContextMenuCommand,
        badge: Option<String>,
        destructive: bool,
    },
    ParamBar {
        address: ParamAddress,
        label_override: Option<String>,
    },
    SubMenu {
        title: String,
        entries: Vec<ContextMenuEntry>,
    },
}

/// One interactive row inside a [`ContextMenuPage`].
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuEntry {
    pub tag: Option<char>,
    pub label: String,
    pub kind: ContextMenuEntryKind,
}

impl ContextMenuEntry {
    fn action(
        tag: char,
        label: impl Into<String>,
        command: ContextMenuCommand,
        badge: Option<String>,
        destructive: bool,
    ) -> Self {
        let safe = SafeTag::new(tag)
            .unwrap_or_else(|| panic!("invalid reserved context menu mnemonic tag: {tag:?}"));
        Self {
            tag: Some(safe.as_char()),
            label: label.into(),
            kind: ContextMenuEntryKind::Action {
                command,
                badge,
                destructive,
            },
        }
    }

    fn param_bar(
        tag: Option<char>,
        label: impl Into<String>,
        address: ParamAddress,
        label_override: Option<String>,
    ) -> Self {
        let verified = tag.map(|c| {
            SafeTag::new(c)
                .unwrap_or_else(|| panic!("invalid reserved context menu mnemonic tag: {c:?}"))
                .as_char()
        });
        Self {
            tag: verified,
            label: label.into(),
            kind: ContextMenuEntryKind::ParamBar {
                address,
                label_override,
            },
        }
    }

    fn submenu(
        tag: char,
        label: impl Into<String>,
        title: impl Into<String>,
        entries: Vec<ContextMenuEntry>,
    ) -> Self {
        let safe = SafeTag::new(tag)
            .unwrap_or_else(|| panic!("invalid reserved context menu mnemonic tag: {tag:?}"));
        Self {
            tag: Some(safe.as_char()),
            label: label.into(),
            kind: ContextMenuEntryKind::SubMenu {
                title: title.into(),
                entries,
            },
        }
    }
}

/// One level of the navigation stack inside [`ContextMenuState`].
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuPage {
    pub title: String,
    pub subtitle: Option<String>,
    pub entries: Vec<ContextMenuEntry>,
    pub cursor: usize,
}

impl ContextMenuPage {
    pub fn clamped_cursor(&self) -> usize {
        if self.entries.is_empty() {
            0
        } else {
            self.cursor.min(self.entries.len() - 1)
        }
    }

    pub fn focused_entry(&self) -> Option<&ContextMenuEntry> {
        self.entries.get(self.clamped_cursor())
    }
}

/// Active modal state for `Mode::ContextMenu`.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuState {
    pub target: ContextMenuTarget,
    pub origin: ContextMenuOrigin,
    pub stack: Vec<ContextMenuPage>,
}

impl ContextMenuState {
    pub fn active_page(&self) -> Option<&ContextMenuPage> {
        self.stack.last()
    }

    pub fn active_page_mut(&mut self) -> Option<&mut ContextMenuPage> {
        self.stack.last_mut()
    }

    pub fn can_go_back(&self) -> bool {
        self.stack.len() > 1
    }

    pub fn breadcrumb(&self) -> Vec<String> {
        self.stack.iter().map(|p| p.title.clone()).collect()
    }
}

/// Safe mnemonic tag for each addable Eurorack module kind (`ModuleKindTag::ADDABLE`).
const fn module_kind_mnemonic(kind: ModuleKindTag) -> char {
    match kind {
        ModuleKindTag::Vco => 'v',
        ModuleKindTag::Sampler => 'm',
        ModuleKindTag::Noise => 'n',
        ModuleKindTag::Env => 'e',
        ModuleKindTag::Lfo => 'o',
        ModuleKindTag::Filter => 'f',
        ModuleKindTag::Vca => 'c',
        ModuleKindTag::Drive => 'd',
        ModuleKindTag::LoFi => 'i',
        ModuleKindTag::Resonator => 'r',
        ModuleKindTag::Out => 'u',
    }
}

/// Safe mnemonic tag for each of the 8 native insert effects (`EffectKindTag::ALL`).
const fn effect_kind_mnemonic(kind: EffectKindTag) -> char {
    match kind {
        EffectKindTag::Eq => 'e',
        EffectKindTag::Filter => 'f',
        EffectKindTag::Compressor => 'c',
        EffectKindTag::Drive => 'd',
        EffectKindTag::Delay => 'y',
        EffectKindTag::Chorus => 'o',
        EffectKindTag::Reverb => 'r',
        EffectKindTag::Limiter => 'i',
    }
}

/// Ordered canonical effect choices for "Add Effect" / "Add Insert FX" sub-menus.
const EFFECT_MENU_ORDER: [EffectKindTag; 8] = [
    EffectKindTag::Eq,
    EffectKindTag::Filter,
    EffectKindTag::Compressor,
    EffectKindTag::Drive,
    EffectKindTag::Delay,
    EffectKindTag::Chorus,
    EffectKindTag::Reverb,
    EffectKindTag::Limiter,
];

fn dynamic_param_tag(idx: usize) -> Option<char> {
    DYNAMIC_PARAM_TAGS.get(idx).copied()
}

fn add_effect_entries(channel: ChannelRef) -> Vec<ContextMenuEntry> {
    EFFECT_MENU_ORDER
        .into_iter()
        .map(|kind| {
            ContextMenuEntry::action(
                effect_kind_mnemonic(kind),
                kind.label(),
                ContextMenuCommand::AddEffect { channel, kind },
                Some(kind.short_tag().into()),
                false,
            )
        })
        .collect()
}

fn add_module_entries(instrument_id: Id, zone_id: u16) -> Vec<ContextMenuEntry> {
    ModuleKindTag::ADDABLE
        .iter()
        .copied()
        .map(|kind| {
            ContextMenuEntry::action(
                module_kind_mnemonic(kind),
                kind.label(),
                ContextMenuCommand::RackAddModule {
                    instrument_id,
                    zone_id,
                    kind,
                },
                Some(kind.short_badge().into()),
                false,
            )
        })
        .collect()
}

fn param_is_discrete_for_app(app: &App, address: ParamAddress) -> bool {
    match address {
        ParamAddress::Module { param, .. } => param.is_discrete(),
        ParamAddress::Zone { param, .. } => param.is_discrete(),
        ParamAddress::Effect { param, .. } => param.is_discrete(),
        ParamAddress::Node { param, .. } => matches!(
            param,
            cadence_core::params::NodeParam::Transpose
                | cadence_core::params::NodeParam::RatchetCount
                | cadence_core::params::NodeParam::ShiftSteps
                | cadence_core::params::NodeParam::ArpRate
                | cadence_core::params::NodeParam::RangeLow
                | cadence_core::params::NodeParam::RangeHigh
                | cadence_core::params::NodeParam::DegreeOffset
        ),
        ParamAddress::Lane {
            slot: VoiceSlotParam::Transpose,
            ..
        } => true,
        _ => {
            let _ = app;
            false
        }
    }
}

impl App {
    /// Inspect the active context menu state when `Mode::ContextMenu` is open.
    pub fn context_menu(&self) -> Option<&ContextMenuState> {
        self.modal
            .context_menu()
            .filter(|_| self.input.mode == Mode::ContextMenu)
    }

    /// Resolve the focused domain entity across every deck and open its keyboard-anchored
    /// contextual menu (`;`).
    pub fn open_context_menu_from_focus(&mut self) -> Result<Outcome> {
        let target = self.context_menu_target_from_focus();
        self.open_context_menu(target, ContextMenuOrigin::Keyboard);
        Ok(Outcome::default())
    }

    /// Open a contextual menu for an explicit [`ContextMenuTarget`] and [`ContextMenuOrigin`].
    pub fn open_context_menu(&mut self, target: ContextMenuTarget, origin: ContextMenuOrigin) {
        let page = self.build_context_menu_page(target);
        let resume = match self.input.mode {
            Mode::Edit => Some(Mode::Edit),
            Mode::Jam => Some(Mode::Jam),
            Mode::ContextMenu => self.input.resume_mode.clone(),
            _ => None,
        };
        self.input.resume_mode = resume;
        let title = page.title.clone();
        let state = ContextMenuState {
            target,
            origin,
            stack: vec![page],
        };
        self.enter_modal(Mode::ContextMenu, ActiveModal::ContextMenu(Box::new(state)));
        self.status = format!("{title} · j/k move · h/l scrub/sub · Enter run · Esc/; close");
    }

    /// Close the active context menu cleanly, restoring the mode active before it opened.
    pub(crate) fn close_context_menu(&mut self) {
        let resume = self.take_resume_mode();
        self.close_modal_to(resume);
    }

    /// Resolve the authoritative [`ContextMenuTarget`] for whatever deck and cursor currently
    /// own keyboard focus.
    pub fn context_menu_target_from_focus(&self) -> ContextMenuTarget {
        use crate::keymap::NormalScope;
        let scope = self.normal_scope();
        match scope {
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if let Some(pid) = self.selected_placement {
                    if let Some(block) = self.block(pid) {
                        return ContextMenuTarget::ArrangePlacement {
                            lane_id: block.lane,
                            placement_id: pid,
                            start_step: block.start_step().max(0) as u32,
                        };
                    }
                }
                if let Some(lane_id) = self.selected_lane.filter(|&id| self.lane(id).is_some()) {
                    return ContextMenuTarget::ArrangeLane { lane_id };
                }
                if let Some(sec) = self.section_at_cursor() {
                    return ContextMenuTarget::ArrangeSection {
                        instance_id: sec.instance,
                    };
                }
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Arrange,
                }
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => {
                if let Some(node_id) = self.selected_node.filter(|&id| self.node(id).is_some()) {
                    ContextMenuTarget::PatternStep {
                        node_id,
                        step: self.cursor,
                    }
                } else {
                    ContextMenuTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    }
                }
            }
            NormalScope::DetailInstrumentPanel
            | NormalScope::DetailInstrumentPatchbay
            | NormalScope::DetailInstrumentZones => {
                let inst_id = self.detail_instrument().or(self.selected_instrument);
                if let Some(instrument_id) = inst_id {
                    if let Some(inst) = self.instrument(instrument_id) {
                        let z_idx = self.active_zone_index(&inst.rack);
                        if let Some(zone) = inst.rack.zones.get(z_idx) {
                            let zone_id = zone.id;
                            match self.rack_ui.tab {
                                RackTab::Zones => {
                                    return ContextMenuTarget::RackZone {
                                        instrument_id,
                                        zone_id,
                                    };
                                }
                                RackTab::Patchbay => {
                                    if let Some(cable_id) = self
                                        .rack_ui
                                        .patchbay_cable_id
                                        .filter(|&cid| zone.cable(cid).is_some())
                                    {
                                        return ContextMenuTarget::RackCable {
                                            instrument_id,
                                            zone_id,
                                            cable_id,
                                        };
                                    }
                                    if let Some(module_id) = self
                                        .focused_patchbay_module_in(zone)
                                        .or_else(|| zone.modules.first().map(|m| m.id))
                                    {
                                        return ContextMenuTarget::RackModule {
                                            instrument_id,
                                            zone_id,
                                            module_id,
                                        };
                                    }
                                }
                                RackTab::Panel => {
                                    if let Some(module_id) = self
                                        .focused_rack_module_id(&inst.rack)
                                        .or_else(|| zone.modules.first().map(|m| m.id))
                                    {
                                        return ContextMenuTarget::RackModule {
                                            instrument_id,
                                            zone_id,
                                            module_id,
                                        };
                                    }
                                }
                            }
                            return ContextMenuTarget::RackZone {
                                instrument_id,
                                zone_id,
                            };
                        }
                    }
                }
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Instrument,
                }
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                if let Detail::Effect(device_id) = self.detail {
                    if let Some((channel, _)) = self.effect(device_id) {
                        return ContextMenuTarget::Effect { channel, device_id };
                    }
                }
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Effect,
                }
            }
            NormalScope::Mixer => {
                if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                    if let Some(device_id) = self.mixer_focused_insert(idx) {
                        return ContextMenuTarget::Effect {
                            channel: self.selected_channel,
                            device_id,
                        };
                    }
                }
                ContextMenuTarget::MixerChannel {
                    channel: self.selected_channel,
                }
            }
            NormalScope::DetailChannel => {
                let channel = match self.detail {
                    Detail::Channel(ch) => ch,
                    _ => self.selected_channel,
                };
                if let Some(&crate::ControlTarget::Effect(device_id)) = self
                    .control_descriptors()
                    .get(self.control_cursor)
                    .map(|c| &c.target)
                {
                    return ContextMenuTarget::Effect { channel, device_id };
                }
                ContextMenuTarget::MixerChannel { channel }
            }
            NormalScope::DetailPlacement => {
                if let Detail::Placement(placement_id) = self.detail {
                    if let Some(block) = self.block(placement_id) {
                        return ContextMenuTarget::ArrangePlacement {
                            lane_id: block.lane,
                            placement_id,
                            start_step: block.start_step().max(0) as u32,
                        };
                    }
                }
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Placement,
                }
            }
            NormalScope::DetailLane => {
                if let Detail::Lane(lane_id) = self.detail {
                    return ContextMenuTarget::ArrangeLane { lane_id };
                }
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Lane,
                }
            }
            NormalScope::Sample => {
                if let Some((instrument_id, zone_id, module_id)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                {
                    let slice_index = self
                        .sampler_module_at(instrument_id, zone_id, module_id)
                        .and_then(|smp| {
                            let frames =
                                self.module_sample_frames(instrument_id, zone_id, module_id);
                            let (start, end) = effective_sampler_bounds(smp, frames);
                            let regions = cadence_core::dsp::slice_regions(&smp.slices, start, end);
                            active_slice_index_for_cursor(&regions, self.sample_ui.cursor_frame)
                        });
                    return ContextMenuTarget::Sample {
                        instrument_id,
                        zone_id,
                        module_id,
                        slice_index,
                    };
                }
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Sample,
                }
            }
            NormalScope::BankLaunch => ContextMenuTarget::Bank {
                lane_idx: self.view_state.bank_lane_idx,
                slot_idx: Some(self.view_state.bank_launch_idx),
            },
            NormalScope::BankMaterial => {
                if let Some(node_id) = self.selected_node.filter(|&id| self.node(id).is_some()) {
                    ContextMenuTarget::PatternStep { node_id, step: 0 }
                } else {
                    ContextMenuTarget::Bank {
                        lane_idx: self.view_state.bank_lane_idx,
                        slot_idx: None,
                    }
                }
            }
            NormalScope::GraphSignal => ContextMenuTarget::GraphNode {
                is_composition: false,
                col: self.view_state.graph_col,
                row: self.view_state.graph_row,
            },
            NormalScope::GraphComposition => ContextMenuTarget::GraphNode {
                is_composition: true,
                col: self.view_state.composition_col,
                row: self.view_state.composition_row,
            },
            NormalScope::Macros => ContextMenuTarget::MacroSlot {
                index: self
                    .view_state
                    .macro_cursor
                    .min(cadence_core::macros::MAX_PROJECT_MACROS.saturating_sub(1))
                    as u8,
            },
            NormalScope::Take => ContextMenuTarget::DeckGeneric {
                deck: DeckKind::Take,
            },
            NormalScope::DevicesAudio | NormalScope::DevicesMidi => {
                ContextMenuTarget::DeckGeneric {
                    deck: DeckKind::Midi,
                }
            }
            NormalScope::Global => {
                let deck = self
                    .layout
                    .deck(self.layout.focus())
                    .map_or(DeckKind::Arrange, |d| d.kind);
                ContextMenuTarget::DeckGeneric { deck }
            }
        }
    }

    /// Build the root [`ContextMenuPage`] for any [`ContextMenuTarget`].
    pub fn build_context_menu_page(&self, target: ContextMenuTarget) -> ContextMenuPage {
        match target {
            ContextMenuTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => self.build_arrange_placement_menu(lane_id, placement_id, start_step),
            ContextMenuTarget::ArrangeLane { lane_id } => self.build_arrange_lane_menu(lane_id),
            ContextMenuTarget::ArrangeSection { instance_id } => {
                self.build_arrange_section_menu(instance_id)
            }
            ContextMenuTarget::PatternStep { node_id, step } => {
                self.build_pattern_menu(node_id, step)
            }
            ContextMenuTarget::RackModule {
                instrument_id,
                zone_id,
                module_id,
            } => self.build_rack_module_menu(instrument_id, zone_id, module_id),
            ContextMenuTarget::RackCable {
                instrument_id,
                zone_id,
                cable_id,
            } => self.build_rack_cable_menu(instrument_id, zone_id, cable_id),
            ContextMenuTarget::RackZone {
                instrument_id,
                zone_id,
            } => self.build_rack_zone_menu(instrument_id, zone_id),
            ContextMenuTarget::Effect { channel, device_id } => {
                self.build_effect_menu(channel, device_id)
            }
            ContextMenuTarget::MixerChannel { channel } => self.build_mixer_channel_menu(channel),
            ContextMenuTarget::Sample {
                instrument_id,
                zone_id,
                module_id,
                slice_index,
            } => self.build_sample_menu(instrument_id, zone_id, module_id, slice_index),
            ContextMenuTarget::Bank { lane_idx, slot_idx } => {
                self.build_bank_menu(lane_idx, slot_idx)
            }
            ContextMenuTarget::GraphNode {
                is_composition,
                col,
                row,
            } => self.build_graph_menu(is_composition, col, row),
            ContextMenuTarget::MacroSlot { index } => self.build_macro_menu(index),
            ContextMenuTarget::DeckGeneric { deck } => self.build_deck_generic_menu(deck),
        }
    }

    fn build_arrange_placement_menu(
        &self,
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    ) -> ContextMenuPage {
        let block = self.block(placement_id);
        let lane = self.lane(lane_id);
        let lane_name = lane.map_or_else(|| "Lane".to_string(), |l| l.name.clone());
        let block_label = block
            .as_ref()
            .and_then(|b| b.as_play().map(|p| self.node_name(p.node)))
            .unwrap_or_else(|| "Placement".to_string());
        let bar = self
            .doc
            .project()
            .bar_map()
            .bar_at_step(u64::from(start_step))
            .bar
            + 1;

        let mut sculpt_entries = Vec::new();
        let mut p_idx = 0usize;
        if let Some(l) = lane {
            for &slot in VoiceSlotParam::ALL {
                let addr = ParamAddress::Lane { lane: l.id, slot };
                sculpt_entries.push(ContextMenuEntry::param_bar(
                    dynamic_param_tag(p_idx),
                    format!("Lane {}", slot.label()),
                    addr,
                    Some(format!("Lane {}", slot.label())),
                ));
                p_idx += 1;
            }
            let inst_id = l.instrument;
            if self.instrument(inst_id).is_some() {
                for param in [
                    RackParam::Cutoff,
                    RackParam::Resonance,
                    RackParam::Gain,
                    RackParam::Pan,
                ] {
                    let addr = ParamAddress::Rack {
                        instrument: inst_id,
                        param,
                    };
                    sculpt_entries.push(ContextMenuEntry::param_bar(
                        dynamic_param_tag(p_idx),
                        format!("Rack {}", param.label()),
                        addr,
                        Some(format!("Rack {}", param.label())),
                    ));
                    p_idx += 1;
                }
            }
        }
        if let Some(play) = block.as_ref().and_then(|b| b.as_play()) {
            if let Some(node) = self.node(play.node) {
                for &param in node.body.supported_params() {
                    let addr = ParamAddress::Node {
                        node: node.id,
                        param,
                    };
                    sculpt_entries.push(ContextMenuEntry::param_bar(
                        dynamic_param_tag(p_idx),
                        format!("Node {}", param.label()),
                        addr,
                        Some(format!("Node {}", param.label())),
                    ));
                    p_idx += 1;
                }
            }
        }

        let transform_entries = vec![
            ContextMenuEntry::action(
                'u',
                "Transpose +12 st",
                ContextMenuCommand::WrapPlacement {
                    placement_id,
                    wrap: PlacementQuickWrap::TransposeUpOctave,
                },
                Some("+1 OCT".into()),
                false,
            ),
            ContextMenuEntry::action(
                'n',
                "Transpose -12 st",
                ContextMenuCommand::WrapPlacement {
                    placement_id,
                    wrap: PlacementQuickWrap::TransposeDownOctave,
                },
                Some("-1 OCT".into()),
                false,
            ),
            ContextMenuEntry::action(
                'r',
                "Reverse",
                ContextMenuCommand::WrapPlacement {
                    placement_id,
                    wrap: PlacementQuickWrap::Reverse,
                },
                Some("MIRROR".into()),
                false,
            ),
            ContextMenuEntry::action(
                's',
                "Swing 18%",
                ContextMenuCommand::WrapPlacement {
                    placement_id,
                    wrap: PlacementQuickWrap::Swing,
                },
                Some("GROOVE".into()),
                false,
            ),
            ContextMenuEntry::action(
                'c',
                "Chance 75%",
                ContextMenuCommand::WrapPlacement {
                    placement_id,
                    wrap: PlacementQuickWrap::Chance,
                },
                Some("PROB".into()),
                false,
            ),
            ContextMenuEntry::action(
                '2',
                "Ratchet ×2",
                ContextMenuCommand::WrapPlacement {
                    placement_id,
                    wrap: PlacementQuickWrap::RatchetDouble,
                },
                Some("SUBDIV".into()),
                false,
            ),
            ContextMenuEntry::action(
                'w',
                "Add Custom Transform…",
                ContextMenuCommand::OpenWrapPlacementForm { placement_id },
                Some("WRAP".into()),
                false,
            ),
        ];

        let mut entries = vec![
            ContextMenuEntry::action(
                'o',
                "Open Pattern",
                ContextMenuCommand::OpenArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                },
                Some("ENTER".into()),
                false,
            ),
            ContextMenuEntry::action(
                'i',
                "Inspect / Detail",
                ContextMenuCommand::InspectPlacement { placement_id },
                Some("DECK".into()),
                false,
            ),
        ];
        if !sculpt_entries.is_empty() {
            entries.push(ContextMenuEntry::submenu(
                's',
                "Sculpt Params",
                "SCULPT PARAMS",
                sculpt_entries,
            ));
        }
        entries.extend([
            ContextMenuEntry::submenu('t', "Add Transform", "ADD TRANSFORM", transform_entries),
            ContextMenuEntry::action(
                'f',
                "Fork Node",
                ContextMenuCommand::ForkPlacement { placement_id },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'd',
                "Duplicate",
                ContextMenuCommand::DuplicatePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'b',
                "Bounce to Sampler",
                ContextMenuCommand::BounceLane { lane_id },
                Some("WAV".into()),
                false,
            ),
            ContextMenuEntry::action(
                'z',
                "Reset Zoom",
                ContextMenuCommand::ResetDeckZoom {
                    deck: DeckKind::Arrange,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'x',
                "Delete Placement",
                ContextMenuCommand::DeletePlacement { placement_id },
                None,
                true,
            ),
        ]);

        ContextMenuPage {
            title: format!("PLACEMENT · {block_label}"),
            subtitle: Some(format!("{lane_name} · Bar {bar}")),
            entries,
            cursor: 0,
        }
    }

    fn build_arrange_lane_menu(&self, lane_id: Id) -> ContextMenuPage {
        let lane = self.lane(lane_id);
        let lane_name = lane.map_or_else(|| format!("Lane #{lane_id}"), |l| l.name.clone());
        let inst_id = lane.map(|l| l.instrument);
        let inst_name = inst_id
            .and_then(|id| self.instrument(id))
            .map(|i| i.name.clone());
        let muted = self.effective_lane_muted(lane_id);
        let solo = self.effective_lane_solo(lane_id);

        let mut sculpt_entries = Vec::new();
        let mut p_idx = 0usize;
        if let Some(ch) = inst_id
            .and_then(|id| self.instrument(id))
            .map(|i| ChannelRef::Channel(i.channel))
        {
            sculpt_entries.push(ContextMenuEntry::param_bar(
                dynamic_param_tag(p_idx),
                "Fader",
                ParamAddress::Channel {
                    channel: ch,
                    param: ChannelParam::Gain,
                },
                Some("Fader".into()),
            ));
            p_idx += 1;
            sculpt_entries.push(ContextMenuEntry::param_bar(
                dynamic_param_tag(p_idx),
                "Pan",
                ParamAddress::Channel {
                    channel: ch,
                    param: ChannelParam::Pan,
                },
                Some("Pan".into()),
            ));
            p_idx += 1;
            if let ChannelRef::Channel(cid) = ch {
                if let Some(c) = self.channel(cid) {
                    for send in &c.sends {
                        let dst = self.channel_name(ChannelRef::Channel(send.target));
                        sculpt_entries.push(ContextMenuEntry::param_bar(
                            dynamic_param_tag(p_idx),
                            format!("Send → {dst}"),
                            ParamAddress::Send {
                                channel: ch,
                                target: send.target,
                            },
                            Some(format!("Send → {dst}")),
                        ));
                        p_idx += 1;
                    }
                }
            }
        }
        if lane.is_some() {
            for &slot in VoiceSlotParam::ALL {
                sculpt_entries.push(ContextMenuEntry::param_bar(
                    dynamic_param_tag(p_idx),
                    format!("Lane {}", slot.label()),
                    ParamAddress::Lane {
                        lane: lane_id,
                        slot,
                    },
                    Some(format!("Lane {}", slot.label())),
                ));
                p_idx += 1;
            }
        }

        let mut entries = vec![
            ContextMenuEntry::action(
                'm',
                "Toggle Mute",
                ContextMenuCommand::ToggleLaneMute { lane_id },
                Some(if muted { "MUTED" } else { "ACTIVE" }.into()),
                false,
            ),
            ContextMenuEntry::action(
                's',
                "Toggle Solo",
                ContextMenuCommand::ToggleLaneSolo { lane_id },
                Some(if solo { "SOLO" } else { "OFF" }.into()),
                false,
            ),
            ContextMenuEntry::action(
                'a',
                "Audition Instrument",
                ContextMenuCommand::AuditionLane { lane_id },
                None,
                false,
            ),
        ];
        if let Some(instrument_id) = inst_id {
            entries.push(ContextMenuEntry::action(
                'i',
                "Open Instrument Rack",
                ContextMenuCommand::OpenInstrument { instrument_id },
                inst_name.clone(),
                false,
            ));
        }
        if !sculpt_entries.is_empty() {
            entries.push(ContextMenuEntry::submenu(
                'p',
                "Sculpt Mixer",
                "SCULPT MIXER",
                sculpt_entries,
            ));
        }
        entries.extend([
            ContextMenuEntry::action(
                'b',
                "Bounce Lane",
                ContextMenuCommand::BounceLane { lane_id },
                Some("WAV".into()),
                false,
            ),
            ContextMenuEntry::action(
                'r',
                "Rename Lane",
                ContextMenuCommand::RenameLane { lane_id },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'z',
                "Reset Zoom",
                ContextMenuCommand::ResetDeckZoom {
                    deck: DeckKind::Arrange,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'x',
                "Delete Lane",
                ContextMenuCommand::DeleteLane { lane_id },
                None,
                true,
            ),
        ]);

        ContextMenuPage {
            title: format!("LANE · {lane_name}"),
            subtitle: inst_name.map(|n| format!("Instrument: {n}")),
            entries,
            cursor: 0,
        }
    }

    fn build_arrange_section_menu(&self, instance_id: Id) -> ContextMenuPage {
        let project = self.doc.project();
        let inst = project.instance(instance_id);
        let section_id = inst.map(|i| i.section).unwrap_or(0);
        let sec = project.section(section_id);
        let sec_name = sec.map_or_else(|| "Section".to_string(), |s| s.name.clone());
        let subtitle = inst.map(|i| {
            let bar = project.bar_map().bar_at_step(u64::from(i.start_step)).bar + 1;
            format!("Instance @ Bar {bar}")
        });

        let mut conductor_entries = Vec::new();
        let mut p_idx = 0usize;
        if sec.is_some() {
            for slot in [ConductorSlotParam::Tempo, ConductorSlotParam::Feel] {
                conductor_entries.push(ContextMenuEntry::param_bar(
                    dynamic_param_tag(p_idx),
                    format!("Section {}", slot.label()),
                    ParamAddress::Section {
                        section: section_id,
                        slot,
                    },
                    Some(format!("Section {}", slot.label())),
                ));
                p_idx += 1;
            }
        }
        for slot in [ConductorSlotParam::Tempo, ConductorSlotParam::Feel] {
            conductor_entries.push(ContextMenuEntry::param_bar(
                dynamic_param_tag(p_idx),
                format!("Song {}", slot.label()),
                ParamAddress::Song { slot },
                Some(format!("Song {}", slot.label())),
            ));
            p_idx += 1;
        }

        let entries = vec![
            ContextMenuEntry::action(
                'r',
                "Rename / Edit Section",
                ContextMenuCommand::EditSection { section_id },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'd',
                "Duplicate Section",
                ContextMenuCommand::DuplicateSection { instance_id },
                None,
                false,
            ),
            ContextMenuEntry::submenu(
                't',
                "Sculpt Conductor",
                "SCULPT CONDUCTOR",
                conductor_entries,
            ),
            ContextMenuEntry::action(
                'x',
                "Delete Section",
                ContextMenuCommand::DeleteSection { section_id },
                None,
                true,
            ),
        ];

        ContextMenuPage {
            title: format!("SECTION · {sec_name}"),
            subtitle,
            entries,
            cursor: 0,
        }
    }

    fn build_pattern_menu(&self, node_id: Id, step: usize) -> ContextMenuPage {
        let node = self.node(node_id);
        let name = node.map_or_else(|| "Pattern".to_string(), Node::display_name);
        let subtitle = Some(format!("Step {}", step + 1));

        let transform_entries = vec![
            ContextMenuEntry::action(
                '+',
                "Transpose +12",
                ContextMenuCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Transpose(12),
                },
                Some("+1 OCT".into()),
                false,
            ),
            ContextMenuEntry::action(
                '-',
                "Transpose -12",
                ContextMenuCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Transpose(-12),
                },
                Some("-1 OCT".into()),
                false,
            ),
            ContextMenuEntry::action(
                'r',
                "Reverse",
                ContextMenuCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Reverse,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'i',
                "Invert",
                ContextMenuCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Invert,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'd',
                "Double Length",
                ContextMenuCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::DoubleLength,
                },
                Some("×2".into()),
                false,
            ),
            ContextMenuEntry::action(
                'v',
                "Halve Length",
                ContextMenuCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::HalveLength,
                },
                Some("÷2".into()),
                false,
            ),
            ContextMenuEntry::action(
                'w',
                "Add Transform…",
                ContextMenuCommand::DerivePattern { node_id },
                Some("DERIVE".into()),
                false,
            ),
        ];

        let mut entries = vec![
            ContextMenuEntry::action(
                'e',
                "Edit Mode",
                ContextMenuCommand::EnterEditMode,
                Some("EDIT".into()),
                false,
            ),
            ContextMenuEntry::submenu('t', "Transform", "TRANSFORM PATTERN", transform_entries),
        ];

        if let Some(n) = node {
            let params = n.body.supported_params();
            if !params.is_empty() {
                let param_entries: Vec<ContextMenuEntry> = params
                    .iter()
                    .enumerate()
                    .map(|(i, &param)| {
                        ContextMenuEntry::param_bar(
                            dynamic_param_tag(i),
                            param.label(),
                            ParamAddress::Node { node: n.id, param },
                            Some(param.label().into()),
                        )
                    })
                    .collect();
                entries.push(ContextMenuEntry::submenu(
                    's',
                    "Sculpt Params",
                    "SCULPT PATTERN",
                    param_entries,
                ));
            }
        }

        entries.extend([
            ContextMenuEntry::action(
                'f',
                "Fork Pattern",
                ContextMenuCommand::ForkNode { node_id },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'a',
                "Audition",
                ContextMenuCommand::AuditionNode { node_id },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'z',
                "Reset Zoom",
                ContextMenuCommand::ResetDeckZoom {
                    deck: DeckKind::Pattern,
                },
                None,
                false,
            ),
        ]);

        ContextMenuPage {
            title: format!("PATTERN · {name}"),
            subtitle,
            entries,
            cursor: 0,
        }
    }

    fn focused_automatable_control_param(&self) -> Option<ParamAddress> {
        let controls = self.control_descriptors();
        controls
            .get(self.control_cursor)
            .and_then(|c| match c.target {
                crate::ControlTarget::Param(addr) if addr.is_automatable() => Some(addr),
                _ => None,
            })
    }

    fn build_rack_module_menu(
        &self,
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    ) -> ContextMenuPage {
        let inst = self.instrument(instrument_id);
        let zone = inst.and_then(|i| i.rack.zone(zone_id));
        let module = zone.and_then(|z| z.module(module_id));
        let inst_name = inst.map_or_else(|| "Rack".to_string(), |i| i.name.clone());
        let mod_name = module.map_or_else(|| format!("Module #{module_id}"), |m| m.name.clone());
        let tag = module.map(|m| m.kind.tag());

        let mut sculpt_entries = Vec::new();
        let mut first_automatable: Option<ParamAddress> = None;
        if let Some(kind_tag) = tag {
            for (i, &param) in kind_tag
                .params()
                .iter()
                .filter(|p| p.is_automatable())
                .enumerate()
            {
                let addr = ParamAddress::Module {
                    instrument: instrument_id,
                    zone: zone_id,
                    module: module_id,
                    param,
                };
                if first_automatable.is_none() {
                    first_automatable = Some(addr);
                }
                sculpt_entries.push(ContextMenuEntry::param_bar(
                    dynamic_param_tag(i),
                    param.label(),
                    addr,
                    Some(param.label().into()),
                ));
            }
        }

        let is_pinned = inst.is_some_and(|i| {
            i.rack.panel_pins.iter().any(|pin| {
                matches!(
                    pin.target,
                    InstrumentParam::Module {
                        zone: z,
                        module: m,
                        ..
                    } if z == zone_id && m == module_id
                )
            })
        });

        let mut entries = Vec::new();
        if !sculpt_entries.is_empty() {
            entries.push(ContextMenuEntry::submenu(
                's',
                "Sculpt Module",
                format!("SCULPT · {mod_name}"),
                sculpt_entries,
            ));
        }
        entries.push(ContextMenuEntry::submenu(
            'a',
            "Add Module",
            "ADD RACK MODULE",
            add_module_entries(instrument_id, zone_id),
        ));
        entries.push(ContextMenuEntry::action(
            'p',
            if is_pinned {
                "Unpin from Quick Panel"
            } else {
                "Pin to Quick Panel"
            },
            ContextMenuCommand::RackTogglePinModule {
                instrument_id,
                zone_id,
                module_id,
            },
            Some(if is_pinned { "PINNED" } else { "PIN" }.into()),
            false,
        ));
        let learn_param = self
            .focused_automatable_control_param()
            .filter(|addr| match *addr {
                ParamAddress::Module {
                    instrument,
                    zone,
                    module,
                    ..
                } => instrument == instrument_id && zone == zone_id && module == module_id,
                ParamAddress::Zone {
                    instrument, zone, ..
                } => instrument == instrument_id && zone == zone_id,
                ParamAddress::Rack { instrument, .. } => instrument == instrument_id,
                _ => false,
            })
            .or(first_automatable);
        if let Some(address) = learn_param {
            entries.push(ContextMenuEntry::action(
                'M',
                "MIDI Learn",
                ContextMenuCommand::MidiLearnParam { address },
                Some("CC".into()),
                false,
            ));
        }
        entries.push(ContextMenuEntry::action(
            'P',
            "Preset Browser",
            ContextMenuCommand::OpenPresetBrowser { instrument_id },
            None,
            false,
        ));
        entries.push(ContextMenuEntry::action(
            'A',
            "Audition",
            ContextMenuCommand::AuditionInstrument { instrument_id },
            None,
            false,
        ));
        if tag != Some(ModuleKindTag::Out) {
            entries.push(ContextMenuEntry::action(
                'x',
                "Delete Module",
                ContextMenuCommand::RackRemoveModule {
                    instrument_id,
                    zone_id,
                    module_id,
                },
                None,
                true,
            ));
        }

        ContextMenuPage {
            title: format!("MODULE · {mod_name}"),
            subtitle: Some(match tag {
                Some(t) => format!("{inst_name} · {}", t.short_badge()),
                None => inst_name,
            }),
            entries,
            cursor: 0,
        }
    }

    fn build_rack_cable_menu(
        &self,
        instrument_id: Id,
        zone_id: u16,
        cable_id: u16,
    ) -> ContextMenuPage {
        let addr = ParamAddress::Cable {
            instrument: instrument_id,
            zone: zone_id,
            cable: cable_id,
        };
        let detail = self
            .instrument(instrument_id)
            .and_then(|i| i.rack.zone(zone_id))
            .map(|z| self.describe_patchbay_cable(z, cable_id))
            .unwrap_or_else(|| format!("Cable #{cable_id}"));

        let entries = vec![
            ContextMenuEntry::param_bar(
                Some('1'),
                "Cable Amount",
                addr,
                Some("Cable Amount".into()),
            ),
            ContextMenuEntry::action(
                'M',
                "MIDI Learn",
                ContextMenuCommand::MidiLearnParam { address: addr },
                Some("CC".into()),
                false,
            ),
            ContextMenuEntry::action(
                'x',
                "Cut Cable",
                ContextMenuCommand::RackDisconnectCable {
                    instrument_id,
                    zone_id,
                    cable_id,
                },
                None,
                true,
            ),
        ];

        ContextMenuPage {
            title: "PATCH CABLE".into(),
            subtitle: Some(detail),
            entries,
            cursor: 0,
        }
    }

    fn build_rack_zone_menu(&self, instrument_id: Id, zone_id: u16) -> ContextMenuPage {
        let inst = self.instrument(instrument_id);
        let zone = inst.and_then(|i| i.rack.zone(zone_id));
        let inst_name = inst.map_or_else(|| "Rack".to_string(), |i| i.name.clone());
        let zone_name = zone.map_or_else(|| format!("Zone #{zone_id}"), |z| z.name.clone());
        let can_delete = inst.is_some_and(|i| i.rack.zones.len() > 1);

        let sculpt_entries = vec![
            ContextMenuEntry::param_bar(
                Some('1'),
                "Zone Gain",
                ParamAddress::Zone {
                    instrument: instrument_id,
                    zone: zone_id,
                    param: ZoneParam::Gain,
                },
                Some("Gain".into()),
            ),
            ContextMenuEntry::param_bar(
                Some('2'),
                "Zone Pan",
                ParamAddress::Zone {
                    instrument: instrument_id,
                    zone: zone_id,
                    param: ZoneParam::Pan,
                },
                Some("Pan".into()),
            ),
            ContextMenuEntry::param_bar(
                Some('3'),
                "Glide",
                ParamAddress::Zone {
                    instrument: instrument_id,
                    zone: zone_id,
                    param: ZoneParam::Glide,
                },
                Some("Glide".into()),
            ),
            ContextMenuEntry::param_bar(
                Some('4'),
                "Rack Cutoff",
                ParamAddress::Rack {
                    instrument: instrument_id,
                    param: RackParam::Cutoff,
                },
                Some("Rack Cutoff".into()),
            ),
            ContextMenuEntry::param_bar(
                Some('5'),
                "Rack Resonance",
                ParamAddress::Rack {
                    instrument: instrument_id,
                    param: RackParam::Resonance,
                },
                Some("Rack Reso".into()),
            ),
        ];

        let mut entries = vec![
            ContextMenuEntry::submenu(
                's',
                "Sculpt Zone",
                format!("SCULPT · {zone_name}"),
                sculpt_entries,
            ),
            ContextMenuEntry::action(
                'a',
                "Add Zone",
                ContextMenuCommand::RackAddZone { instrument_id },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'B',
                "Sample Browser",
                ContextMenuCommand::BrowseSamples,
                Some("WAV".into()),
                false,
            ),
            ContextMenuEntry::action(
                'W',
                "Open Sample Deck",
                ContextMenuCommand::RackOpenWaveform { instrument_id },
                Some("WAVE".into()),
                false,
            ),
        ];
        let zone_learn_addr = self
            .focused_automatable_control_param()
            .filter(|addr| match *addr {
                ParamAddress::Zone {
                    instrument, zone, ..
                }
                | ParamAddress::Module {
                    instrument, zone, ..
                } => instrument == instrument_id && zone == zone_id,
                ParamAddress::Rack { instrument, .. } => instrument == instrument_id,
                _ => false,
            })
            .unwrap_or(ParamAddress::Zone {
                instrument: instrument_id,
                zone: zone_id,
                param: ZoneParam::Gain,
            });
        entries.push(ContextMenuEntry::action(
            'M',
            "MIDI Learn",
            ContextMenuCommand::MidiLearnParam {
                address: zone_learn_addr,
            },
            Some("CC".into()),
            false,
        ));
        if can_delete {
            entries.push(ContextMenuEntry::action(
                'x',
                "Delete Zone",
                ContextMenuCommand::RackDeleteZone {
                    instrument_id,
                    zone_id,
                },
                None,
                true,
            ));
        }

        ContextMenuPage {
            title: format!("ZONE · {zone_name}"),
            subtitle: Some(inst_name),
            entries,
            cursor: 0,
        }
    }

    fn build_effect_menu(&self, channel: ChannelRef, device_id: Id) -> ContextMenuPage {
        let dev = self.effect(device_id).map(|(_, d)| d);
        let dev_name = dev.map_or_else(|| format!("FX #{device_id}"), |d| d.name.clone());
        let bypassed = dev.is_some_and(|d| d.bypassed);
        let is_filter = dev.is_some_and(|d| matches!(d.kind, EffectKind::Filter(_)));
        let ch_name = self.channel_name(channel).to_string();

        let mut sculpt_entries = Vec::new();
        let mut first_param: Option<ParamAddress> = None;
        if let Some(d) = dev {
            for (i, &param) in d.kind.tag().params().iter().enumerate() {
                let addr = ParamAddress::Effect {
                    device: device_id,
                    param,
                };
                if !addr.is_automatable() {
                    continue;
                }
                if first_param.is_none() {
                    first_param = Some(addr);
                }
                sculpt_entries.push(ContextMenuEntry::param_bar(
                    dynamic_param_tag(i),
                    param.label(),
                    addr,
                    Some(param.label().into()),
                ));
            }
        }

        let mut entries = Vec::new();
        if !sculpt_entries.is_empty() {
            entries.push(ContextMenuEntry::submenu(
                's',
                "Sculpt Effect",
                format!("SCULPT · {dev_name}"),
                sculpt_entries,
            ));
        }
        entries.push(ContextMenuEntry::action(
            'm',
            "Toggle Bypass",
            ContextMenuCommand::ToggleEffectBypass { device_id },
            Some(if bypassed { "BYP" } else { "ON" }.into()),
            false,
        ));
        if is_filter {
            entries.push(ContextMenuEntry::action(
                'p',
                "Groove Browser",
                ContextMenuCommand::OpenGrooveBrowser { device_id },
                Some("GROOVE".into()),
                false,
            ));
        }
        let learn_param = self
            .focused_automatable_control_param()
            .filter(
                |addr| matches!(*addr, ParamAddress::Effect { device, .. } if device == device_id),
            )
            .or(first_param);
        if let Some(address) = learn_param {
            entries.push(ContextMenuEntry::action(
                'M',
                "MIDI Learn",
                ContextMenuCommand::MidiLearnParam { address },
                Some("CC".into()),
                false,
            ));
        }
        entries.push(ContextMenuEntry::submenu(
            'a',
            "Add Effect",
            format!("ADD FX · {ch_name}"),
            add_effect_entries(channel),
        ));
        entries.push(ContextMenuEntry::action(
            'x',
            "Delete Effect",
            ContextMenuCommand::DeleteEffect { device_id },
            None,
            true,
        ));

        ContextMenuPage {
            title: format!("EFFECT · {dev_name}"),
            subtitle: Some(ch_name),
            entries,
            cursor: 0,
        }
    }

    fn build_mixer_channel_menu(&self, channel: ChannelRef) -> ContextMenuPage {
        let ch_name = self.channel_name(channel).to_string();
        let muted = self.doc.flags().channel_muted(channel);
        let solo = self.doc.flags().channel_solo(channel);
        let is_master = channel == ChannelRef::Master;
        let can_send = matches!(channel, ChannelRef::Channel(id) if self.channel(id).is_some_and(|c| c.kind != ChannelKind::Return));

        let mut sculpt_entries = vec![
            ContextMenuEntry::param_bar(
                Some('1'),
                "Fader",
                ParamAddress::Channel {
                    channel,
                    param: ChannelParam::Gain,
                },
                Some("Fader".into()),
            ),
            ContextMenuEntry::param_bar(
                Some('2'),
                "Pan",
                ParamAddress::Channel {
                    channel,
                    param: ChannelParam::Pan,
                },
                Some("Pan".into()),
            ),
        ];
        if let ChannelRef::Channel(id) = channel {
            if let Some(ch) = self.channel(id) {
                for (i, send) in ch.sends.iter().enumerate() {
                    let dst_name = self.channel_name(ChannelRef::Channel(send.target));
                    sculpt_entries.push(ContextMenuEntry::param_bar(
                        dynamic_param_tag(i + 2),
                        format!("Send → {dst_name}"),
                        ParamAddress::Send {
                            channel,
                            target: send.target,
                        },
                        Some(format!("Send → {dst_name}")),
                    ));
                }
            }
        }

        let mut entries = vec![
            ContextMenuEntry::submenu(
                's',
                "Sculpt Strip",
                format!("SCULPT · {ch_name}"),
                sculpt_entries,
            ),
            ContextMenuEntry::action(
                'm',
                "Toggle Mute",
                ContextMenuCommand::ToggleChannelMute { channel },
                Some(if muted { "MUTED" } else { "ON" }.into()),
                false,
            ),
        ];
        if !is_master {
            entries.push(ContextMenuEntry::action(
                'o',
                "Toggle Solo",
                ContextMenuCommand::ToggleChannelSolo { channel },
                Some(if solo { "SOLO" } else { "OFF" }.into()),
                false,
            ));
        }
        entries.push(ContextMenuEntry::submenu(
            'f',
            "Add Insert FX",
            format!("ADD INSERT FX · {ch_name}"),
            add_effect_entries(channel),
        ));
        if can_send {
            entries.push(ContextMenuEntry::action(
                'w',
                "Add Send",
                ContextMenuCommand::CreateSend { channel },
                None,
                false,
            ));
        }
        if let ChannelRef::Channel(id) = channel {
            entries.push(ContextMenuEntry::action(
                'r',
                "Route Output",
                ContextMenuCommand::RouteChannel { channel: id },
                None,
                false,
            ));
        }
        entries.push(ContextMenuEntry::action(
            'c',
            "Clear Clip Indicators",
            ContextMenuCommand::ClearChannelMeters { channel },
            None,
            false,
        ));
        if let ChannelRef::Channel(id) = channel {
            entries.push(ContextMenuEntry::action(
                'x',
                "Delete Channel",
                ContextMenuCommand::DeleteChannel { channel: id },
                None,
                true,
            ));
        }

        let role = match channel {
            ChannelRef::Master => "Master Bus",
            ChannelRef::Channel(id) => match self.channel(id).map(|c| c.kind) {
                Some(ChannelKind::Audio) => "Audio Channel",
                Some(ChannelKind::Group) => "Group Bus",
                Some(ChannelKind::Return) => "Return Bus",
                None => "Channel",
            },
        };

        ContextMenuPage {
            title: format!("MIXER · {ch_name}"),
            subtitle: Some(role.into()),
            entries,
            cursor: 0,
        }
    }

    fn build_sample_menu(
        &self,
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: Option<usize>,
    ) -> ContextMenuPage {
        let inst_name = self
            .instrument(instrument_id)
            .map_or_else(|| "Sampler".to_string(), |i| i.name.clone());
        let subtitle = match slice_index {
            Some(idx) => Some(format!("{inst_name} · Slice #{}", idx + 1)),
            None => Some(inst_name),
        };

        let edit_wav_entries = vec![
            ContextMenuEntry::action(
                'n',
                "Normalize (-0.5 dBFS)",
                ContextMenuCommand::SampleProcess {
                    instrument_id,
                    zone_id,
                    module_id,
                    op: SampleEditOp::Normalize { target_dbfs: -0.5 },
                },
                Some("WAV".into()),
                false,
            ),
            ContextMenuEntry::action(
                't',
                "Trim to Crop Range",
                ContextMenuCommand::SampleProcess {
                    instrument_id,
                    zone_id,
                    module_id,
                    op: SampleEditOp::Trim,
                },
                Some("WAV".into()),
                false,
            ),
            ContextMenuEntry::action(
                'r',
                "Reverse Sample",
                ContextMenuCommand::SampleProcess {
                    instrument_id,
                    zone_id,
                    module_id,
                    op: SampleEditOp::Reverse,
                },
                Some("WAV".into()),
                false,
            ),
            ContextMenuEntry::action(
                'i',
                "Fade In",
                ContextMenuCommand::SampleProcess {
                    instrument_id,
                    zone_id,
                    module_id,
                    op: SampleEditOp::FadeIn { duration_ms: None },
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'o',
                "Fade Out",
                ContextMenuCommand::SampleProcess {
                    instrument_id,
                    zone_id,
                    module_id,
                    op: SampleEditOp::FadeOut { duration_ms: None },
                },
                None,
                false,
            ),
        ];

        let entries = vec![
            ContextMenuEntry::action(
                'a',
                "Audition Sample",
                ContextMenuCommand::SampleAudition {
                    instrument_id,
                    zone_id,
                    module_id,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                't',
                "Detect Transients",
                ContextMenuCommand::SampleDetectTransients {
                    instrument_id,
                    zone_id,
                    module_id,
                },
                Some("AUTO".into()),
                false,
            ),
            ContextMenuEntry::action(
                'g',
                "Equal Grid Slice",
                ContextMenuCommand::SampleEqualGridSlice {
                    instrument_id,
                    zone_id,
                    module_id,
                },
                Some(format!("{}×", self.sample_ui.grid_divisions)),
                false,
            ),
            ContextMenuEntry::submenu('n', "Normalize / Trim", "PROCESS WAV", edit_wav_entries),
            ContextMenuEntry::action(
                'p',
                "Build Pad Kit from Slices",
                ContextMenuCommand::SampleBuildPadKit {
                    instrument_id,
                    zone_id,
                    module_id,
                },
                Some("KIT".into()),
                false,
            ),
            ContextMenuEntry::action(
                'w',
                "Write RIFF Metadata",
                ContextMenuCommand::SampleWriteRiff {
                    instrument_id,
                    zone_id,
                    module_id,
                },
                Some("RIFF".into()),
                false,
            ),
            ContextMenuEntry::action(
                'B',
                "Sample Browser",
                ContextMenuCommand::SampleBrowseAssign,
                None,
                false,
            ),
            ContextMenuEntry::action(
                'z',
                "Reset Zoom",
                ContextMenuCommand::ResetDeckZoom {
                    deck: DeckKind::Sample,
                },
                None,
                false,
            ),
        ];

        ContextMenuPage {
            title: "SAMPLE / SLICE".into(),
            subtitle,
            entries,
            cursor: 0,
        }
    }

    fn build_bank_menu(&self, lane_idx: usize, slot_idx: Option<usize>) -> ContextMenuPage {
        let project_lanes = &self.doc.project().lanes;
        let lane = project_lanes.get(lane_idx).or_else(|| project_lanes.last());
        let lane_name = lane.map_or_else(|| "Bank".to_string(), |l| l.name.clone());
        let muted = lane.is_some_and(|l| self.effective_lane_muted(l.id));
        let solo = lane.is_some_and(|l| self.effective_lane_solo(l.id));
        let subtitle = match slot_idx {
            Some(s) => Some(format!("Slot {}", s + 1)),
            None => Some("Launchpad".into()),
        };

        let entries = vec![
            ContextMenuEntry::action(
                'o',
                "Open Pattern",
                ContextMenuCommand::BankOpenPattern { lane_idx, slot_idx },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'm',
                "Toggle Lane Mute",
                ContextMenuCommand::BankToggleLaneMute { lane_idx },
                Some(if muted { "MUTED" } else { "ON" }.into()),
                false,
            ),
            ContextMenuEntry::action(
                's',
                "Toggle Lane Solo",
                ContextMenuCommand::BankToggleLaneSolo { lane_idx },
                Some(if solo { "SOLO" } else { "OFF" }.into()),
                false,
            ),
            ContextMenuEntry::action(
                'a',
                "Audition",
                ContextMenuCommand::BankAudition { lane_idx, slot_idx },
                None,
                false,
            ),
        ];

        ContextMenuPage {
            title: format!("BANK · {lane_name}"),
            subtitle,
            entries,
            cursor: 0,
        }
    }

    fn build_graph_menu(&self, is_composition: bool, col: usize, row: usize) -> ContextMenuPage {
        let title = if is_composition {
            "COMPOSITION NODE".to_string()
        } else {
            "SIGNAL GRAPH NODE".to_string()
        };
        let subtitle = Some(format!("Col {} · Row {}", col + 1, row + 1));
        let entries = vec![
            ContextMenuEntry::action(
                'o',
                "Open Node",
                ContextMenuCommand::GraphOpenNode {
                    is_composition,
                    col,
                    row,
                },
                Some("ENTER".into()),
                false,
            ),
            ContextMenuEntry::action(
                'm',
                "Toggle Bypass",
                ContextMenuCommand::GraphToggleBypass {
                    is_composition,
                    col,
                    row,
                },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'z',
                "Reset Zoom",
                ContextMenuCommand::ResetDeckZoom {
                    deck: DeckKind::Graph,
                },
                None,
                false,
            ),
        ];

        ContextMenuPage {
            title,
            subtitle,
            entries,
            cursor: 0,
        }
    }

    fn build_macro_menu(&self, index: u8) -> ContextMenuPage {
        let slot_num = usize::from(index) + 1;
        let mac_name = self.doc.project().macro_control(index).map_or_else(
            || format!("M{slot_num}"),
            |m| format!("M{slot_num} {}", m.name),
        );
        let addr = ParamAddress::Macro { index };

        let entries = vec![
            ContextMenuEntry::param_bar(Some('1'), "Macro Value", addr, Some("Macro Value".into())),
            ContextMenuEntry::action(
                'r',
                "Rename Macro",
                ContextMenuCommand::RenameMacro { index },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'a',
                "Add Binding",
                ContextMenuCommand::MacroAddBinding { index },
                None,
                false,
            ),
            ContextMenuEntry::action(
                'M',
                "MIDI Learn Macro",
                ContextMenuCommand::MidiLearnMacro { index },
                Some("CC".into()),
                false,
            ),
            ContextMenuEntry::action(
                'x',
                "Clear Macro",
                ContextMenuCommand::ClearMacro { index },
                None,
                true,
            ),
        ];

        ContextMenuPage {
            title: format!("MACRO · {mac_name}"),
            subtitle: Some("Project Macro".into()),
            entries,
            cursor: 0,
        }
    }

    fn build_deck_generic_menu(&self, deck: DeckKind) -> ContextMenuPage {
        let mut entries = Vec::new();
        if self.normal_scope().supports_edit_mode() {
            entries.push(ContextMenuEntry::action(
                'e',
                "Enter Edit Mode",
                ContextMenuCommand::EnterEditMode,
                Some("EDIT".into()),
                false,
            ));
        }
        entries.push(ContextMenuEntry::action(
            'p',
            "Action Palette",
            ContextMenuCommand::OpenPalette,
            Some(":".into()),
            false,
        ));
        if matches!(
            deck,
            DeckKind::Arrange | DeckKind::Pattern | DeckKind::Sample | DeckKind::Graph
        ) || (deck == DeckKind::Instrument && self.rack_ui.tab == crate::RackTab::Patchbay)
        {
            entries.push(ContextMenuEntry::action(
                'z',
                "Reset Zoom",
                ContextMenuCommand::ResetDeckZoom { deck },
                None,
                false,
            ));
        }
        if let Some(address) = self.focused_automatable_control_param() {
            entries.push(ContextMenuEntry::action(
                'M',
                "MIDI Learn",
                ContextMenuCommand::MidiLearnParam { address },
                Some("CC".into()),
                false,
            ));
        }
        entries.push(ContextMenuEntry::action(
            'f',
            if self.layout.zoomed() {
                "Restore Split Layout"
            } else {
                "Zoom Deck Full-Screen"
            },
            ContextMenuCommand::ToggleDeckZoom,
            Some("zz".into()),
            false,
        ));
        entries.push(ContextMenuEntry::action(
            '?',
            "Open Guide",
            ContextMenuCommand::OpenHelp,
            Some("HELP".into()),
            false,
        ));

        ContextMenuPage {
            title: format!("{} MENU", deck.label().to_ascii_uppercase()),
            subtitle: None,
            entries,
            cursor: 0,
        }
    }

    /// Keyboard handler for `Mode::ContextMenu`.
    pub(crate) fn handle_context_menu(&mut self, key: KeyEvent) -> Result<Outcome> {
        // Never allow unbound Ctrl chords to leak into menu mnemonics.
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Outcome::default());
        }

        // Alt is strictly limited to fine-precision horizontal scrubbing on ParamBars.
        if key.modifiers.contains(KeyModifiers::ALT) {
            return match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    self.context_menu_scrub_focused(-1, false, true)
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    self.context_menu_scrub_focused(1, false, true)
                }
                _ => Ok(Outcome::default()),
            };
        }

        let repeat = key.kind == KeyEventKind::Repeat;
        match key.code {
            KeyCode::Esc | KeyCode::Char(';') => {
                if !repeat {
                    self.close_context_menu();
                }
                Ok(Outcome::default())
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.context_menu_step_cursor(1);
                Ok(Outcome::default())
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.context_menu_step_cursor(-1);
                Ok(Outcome::default())
            }
            KeyCode::Char('l') => self.context_menu_right(false),
            KeyCode::Char('L') => self.context_menu_right(true),
            KeyCode::Right => {
                let coarse = key.modifiers.contains(KeyModifiers::SHIFT);
                self.context_menu_right(coarse)
            }
            KeyCode::Char('h') => self.context_menu_left(false),
            KeyCode::Char('H') => self.context_menu_left(true),
            KeyCode::Left => {
                let coarse = key.modifiers.contains(KeyModifiers::SHIFT);
                self.context_menu_left(coarse)
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if repeat {
                    return Ok(Outcome::default());
                }
                let cursor = self
                    .modal
                    .context_menu()
                    .and_then(ContextMenuState::active_page)
                    .map_or(0, ContextMenuPage::clamped_cursor);
                self.activate_context_menu_item(cursor)
            }
            KeyCode::Char('=') => {
                if repeat {
                    return Ok(Outcome::default());
                }
                let cursor_param = self
                    .modal
                    .context_menu()
                    .and_then(ContextMenuState::active_page)
                    .and_then(|page| {
                        let idx = page.clamped_cursor();
                        page.entries.get(idx).and_then(|e| {
                            matches!(e.kind, ContextMenuEntryKind::ParamBar { .. }).then_some(idx)
                        })
                    });
                if let Some(idx) = cursor_param {
                    return self.activate_context_menu_item(idx);
                }
                Ok(Outcome::default())
            }
            KeyCode::Backspace => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.context_menu_backspace()
            }
            KeyCode::Char(c) if !repeat => {
                let hit_idx = self
                    .modal
                    .context_menu()
                    .and_then(ContextMenuState::active_page)
                    .and_then(|page| page.entries.iter().position(|e| e.tag == Some(c)));
                if let Some(idx) = hit_idx {
                    if let Some(page) = self
                        .modal
                        .context_menu_mut()
                        .and_then(ContextMenuState::active_page_mut)
                    {
                        page.cursor = idx;
                    }
                    let is_param_bar = self
                        .modal
                        .context_menu()
                        .and_then(ContextMenuState::active_page)
                        .and_then(|p| p.entries.get(idx))
                        .is_some_and(|e| matches!(e.kind, ContextMenuEntryKind::ParamBar { .. }));
                    if is_param_bar {
                        // Focusing a ParamBar via mnemonic leaves it selected for immediate h/l scrub.
                        return Ok(Outcome::default());
                    }
                    return self.activate_context_menu_item(idx);
                }
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn context_menu_step_cursor(&mut self, delta: isize) {
        if let Some(page) = self
            .modal
            .context_menu_mut()
            .and_then(ContextMenuState::active_page_mut)
        {
            let len = page.entries.len();
            if len == 0 {
                page.cursor = 0;
                return;
            }
            let cur = page.clamped_cursor() as isize;
            page.cursor = (cur + delta).rem_euclid(len as isize) as usize;
        }
    }

    pub(crate) fn context_menu_hover_item(&mut self, index: usize) {
        if let Some(page) = self
            .modal
            .context_menu_mut()
            .and_then(ContextMenuState::active_page_mut)
        {
            if index < page.entries.len() {
                page.cursor = index;
            }
        }
    }

    pub(crate) fn context_menu_pop_page(&mut self) -> bool {
        let should_close = match self.modal.context_menu_mut() {
            Some(state) if state.stack.len() > 1 => {
                state.stack.pop();
                false
            }
            Some(_) => true,
            None => return false,
        };
        if should_close {
            self.close_context_menu();
        }
        true
    }

    fn context_menu_right(&mut self, coarse: bool) -> Result<Outcome> {
        let focused = self
            .modal
            .context_menu()
            .and_then(ContextMenuState::active_page)
            .and_then(ContextMenuPage::focused_entry)
            .cloned();
        match focused.map(|e| e.kind) {
            Some(ContextMenuEntryKind::ParamBar { .. }) => {
                self.context_menu_scrub_focused(1, coarse, false)
            }
            Some(ContextMenuEntryKind::SubMenu { title, entries }) => {
                if let Some(state) = self.modal.context_menu_mut() {
                    state.stack.push(ContextMenuPage {
                        title,
                        subtitle: None,
                        entries,
                        cursor: 0,
                    });
                }
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn context_menu_left(&mut self, coarse: bool) -> Result<Outcome> {
        let is_param_bar = self
            .modal
            .context_menu()
            .and_then(ContextMenuState::active_page)
            .and_then(ContextMenuPage::focused_entry)
            .is_some_and(|e| matches!(e.kind, ContextMenuEntryKind::ParamBar { .. }));
        if is_param_bar {
            return self.context_menu_scrub_focused(-1, coarse, false);
        }
        if self
            .modal
            .context_menu()
            .is_some_and(ContextMenuState::can_go_back)
        {
            self.context_menu_pop_page();
        }
        Ok(Outcome::default())
    }

    fn context_menu_backspace(&mut self) -> Result<Outcome> {
        let param_addr = self
            .modal
            .context_menu()
            .and_then(ContextMenuState::active_page)
            .and_then(ContextMenuPage::focused_entry)
            .and_then(|e| match e.kind {
                ContextMenuEntryKind::ParamBar { address, .. } => Some(address),
                _ => None,
            });
        if let Some(addr) = param_addr {
            return self.reset_param_default(addr);
        }
        self.context_menu_pop_page();
        Ok(Outcome::default())
    }

    fn context_menu_scrub_focused(&mut self, dir: i8, coarse: bool, fine: bool) -> Result<Outcome> {
        let Some(addr) = self
            .modal
            .context_menu()
            .and_then(ContextMenuState::active_page)
            .and_then(ContextMenuPage::focused_entry)
            .and_then(|e| match e.kind {
                ContextMenuEntryKind::ParamBar { address, .. } => Some(address),
                _ => None,
            })
        else {
            return Ok(Outcome::default());
        };
        if fine && !param_is_discrete_for_app(self, addr) {
            let cur = self
                .live
                .live_value(addr)
                .or_else(|| self.read_param_normalized(addr))
                .unwrap_or(0.5);
            let next = (cur + f32::from(dir) * FINE_SCRUB_NORM_STEP).clamp(0.0, 1.0);
            return self.set_param_normalized_with_key(addr, next, Some(CoalesceKey::Param(addr)));
        }
        self.nudge_param(addr, dir, coarse, true)
    }

    /// Directly scrub the `ParamBar` entry at `index` on the active page to normalized `norm`
    /// (`0.0..=1.0`), coalescing pointer drags into a single Undo transaction.
    pub(crate) fn scrub_context_menu_param(
        &mut self,
        index: usize,
        norm: f32,
        coalesce_key: CoalesceKey,
    ) -> Result<Outcome> {
        let addr = {
            let Some(page) = self
                .modal
                .context_menu_mut()
                .and_then(ContextMenuState::active_page_mut)
            else {
                return Ok(Outcome::default());
            };
            if index >= page.entries.len() {
                return Ok(Outcome::default());
            }
            page.cursor = index;
            match &page.entries[index].kind {
                ContextMenuEntryKind::ParamBar { address, .. } => *address,
                _ => return Ok(Outcome::default()),
            }
        };
        self.set_param_normalized_with_key(addr, norm, Some(coalesce_key))
    }

    /// Activate the entry at `index` on the active [`ContextMenuPage`]:
    /// - `Action`: closes the menu and executes the command
    /// - `SubMenu`: pushes the child page onto the navigation stack
    /// - `ParamBar`: opens unified exact `Mode::ValueInput` for that parameter
    pub(crate) fn activate_context_menu_item(&mut self, index: usize) -> Result<Outcome> {
        let entry = {
            let Some(page) = self
                .modal
                .context_menu_mut()
                .and_then(ContextMenuState::active_page_mut)
            else {
                return Ok(Outcome::default());
            };
            if index >= page.entries.len() {
                return Ok(Outcome::default());
            }
            page.cursor = index;
            page.entries[index].clone()
        };

        match entry.kind {
            ContextMenuEntryKind::SubMenu { title, entries } => {
                if let Some(state) = self.modal.context_menu_mut() {
                    state.stack.push(ContextMenuPage {
                        title,
                        subtitle: None,
                        entries,
                        cursor: 0,
                    });
                }
                Ok(Outcome::default())
            }
            ContextMenuEntryKind::ParamBar { address, .. } => {
                self.begin_param_value_input(address, String::new())
            }
            ContextMenuEntryKind::Action { command, .. } => {
                self.close_context_menu();
                self.execute_context_menu_command(command)
            }
        }
    }

    fn execute_context_menu_command(&mut self, command: ContextMenuCommand) -> Result<Outcome> {
        match command {
            // ── Arrange Placement ──
            ContextMenuCommand::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => self.apply_pointer_op(crate::PointerOp::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            ContextMenuCommand::InspectPlacement { placement_id } => {
                self.select_placement(placement_id)?;
                Ok(Outcome::default())
            }
            ContextMenuCommand::WrapPlacement { placement_id, wrap } => {
                let op = match wrap {
                    PlacementQuickWrap::TransposeUpOctave => {
                        TransformOp::Transpose { semitones: 12 }
                    }
                    PlacementQuickWrap::TransposeDownOctave => {
                        TransformOp::Transpose { semitones: -12 }
                    }
                    PlacementQuickWrap::Reverse => TransformOp::Reverse,
                    PlacementQuickWrap::Swing => TransformOp::Swing { amount: 0.18 },
                    PlacementQuickWrap::Chance => TransformOp::Chance {
                        probability: 0.75,
                        seed: 1,
                    },
                    PlacementQuickWrap::RatchetDouble => TransformOp::Ratchet { count: 2 },
                };
                self.apply(Action::Wrap {
                    site: ChainSite::Placement(placement_id),
                    transform: op,
                    side: Vec::new(),
                    name: None,
                })
            }
            ContextMenuCommand::OpenWrapPlacementForm { placement_id } => {
                self.begin_wrap(ChainSite::Placement(placement_id))
            }
            ContextMenuCommand::ForkPlacement { placement_id } => {
                self.fork_for_placement(placement_id)
            }
            ContextMenuCommand::DuplicatePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                self.selected_lane = Some(lane_id);
                self.selected_placement = Some(placement_id);
                self.arrange_ui.step = start_step;
                self.duplicate_selected_placement()
            }
            ContextMenuCommand::BounceLane { lane_id } => self.apply(Action::Bounce {
                scope: Some(BounceScope::Lane(lane_id)),
                name: None,
                create_lane: true,
                target: None,
            }),
            ContextMenuCommand::DeletePlacement { placement_id } => {
                self.apply(Action::DeletePlacement {
                    placement: placement_id,
                })
            }

            // ── Arrange Lane ──
            ContextMenuCommand::ToggleLaneMute { lane_id } => self.apply(Action::SetLaneMuted {
                lane: lane_id,
                muted: !self.effective_lane_muted(lane_id),
            }),
            ContextMenuCommand::ToggleLaneSolo { lane_id } => self.apply(Action::SetLaneSolo {
                lane: lane_id,
                solo: !self.effective_lane_solo(lane_id),
            }),
            ContextMenuCommand::AuditionLane { lane_id } => {
                if let Ok(out) = self.lane_audition(lane_id) {
                    Ok(out)
                } else if let Some(inst_id) = self.lane(lane_id).map(|l| l.instrument) {
                    self.audition_instrument_preview(inst_id)
                } else {
                    Ok(Outcome::default())
                }
            }
            ContextMenuCommand::OpenInstrument { instrument_id } => {
                self.open_instrument(instrument_id)?;
                Ok(Outcome::default())
            }
            ContextMenuCommand::RenameLane { lane_id } => {
                self.begin_workflow(WorkflowKind::RenameLane(lane_id))
            }
            ContextMenuCommand::DeleteLane { lane_id } => self.request_delete_lane(lane_id),

            // ── Arrange Section ──
            ContextMenuCommand::EditSection { section_id } => {
                self.begin_workflow(WorkflowKind::EditSection(section_id))
            }
            ContextMenuCommand::DuplicateSection { instance_id } => {
                self.duplicate_section_instance(instance_id)
            }
            ContextMenuCommand::DeleteSection { section_id } => {
                self.request_delete_section(section_id)
            }

            // ── Pattern ──
            ContextMenuCommand::EnterEditMode => {
                let scope = self.normal_scope();
                self.enter_edit_mode(scope)
            }
            ContextMenuCommand::PatternTransform { node_id, op } => {
                self.apply_pattern_quick_transform(node_id, op)
            }
            ContextMenuCommand::DerivePattern { node_id } => {
                self.begin_authoring(Draft::derive(Some(node_id)))
            }
            ContextMenuCommand::ForkNode { node_id } => {
                let source = self.node(node_id).context("Node missing")?;
                let name = source.name_str().map(|orig| {
                    crate::unique_name_in(
                        &format!("{orig} fork"),
                        self.doc.project().nodes.iter().filter_map(Node::name_str),
                    )
                });
                self.apply(Action::ForkNode {
                    source: node_id,
                    name,
                })
            }
            ContextMenuCommand::AuditionNode { node_id } => {
                if self.audition_node() == Some(node_id) {
                    self.stop_audition()
                } else {
                    self.start_audition(node_id, None)
                }
            }

            // ── Rack Module / Cable / Zone ──
            ContextMenuCommand::RackAddModule {
                instrument_id,
                zone_id,
                kind,
            } => self.apply(Action::RackAddModule {
                instrument: instrument_id,
                zone: zone_id,
                kind,
                name: None,
            }),
            ContextMenuCommand::RackTogglePinModule {
                instrument_id,
                zone_id,
                module_id,
            } => self.context_menu_toggle_pin_module(instrument_id, zone_id, module_id),
            ContextMenuCommand::MidiLearnParam { address } => {
                let label = self.param_label(address);
                Ok(self.arm_midi_learn_target(MidiTarget::Param { address }, label))
            }
            ContextMenuCommand::OpenPresetBrowser { instrument_id } => {
                self.selected_instrument = Some(instrument_id);
                self.open_preset_browser()
            }
            ContextMenuCommand::AuditionInstrument { instrument_id } => {
                self.audition_instrument_preview(instrument_id)
            }
            ContextMenuCommand::RackRemoveModule {
                instrument_id,
                zone_id,
                module_id,
            } => self.apply(Action::RackRemoveModule {
                instrument: instrument_id,
                zone: zone_id,
                module: module_id,
            }),
            ContextMenuCommand::RackDisconnectCable {
                instrument_id,
                zone_id,
                cable_id,
            } => {
                if self.rack_ui.patchbay_cable_id == Some(cable_id) {
                    self.rack_ui.patchbay_cable_id = None;
                }
                self.apply(Action::RackDisconnectCable {
                    instrument: instrument_id,
                    zone: zone_id,
                    cable: cable_id,
                })
            }
            ContextMenuCommand::RackAddZone { instrument_id } => {
                self.open_rack_add_zone_picker(instrument_id)
            }
            ContextMenuCommand::BrowseSamples => self.browse_samples(),
            ContextMenuCommand::RackOpenWaveform { instrument_id } => {
                self.rack_open_waveform(instrument_id)
            }
            ContextMenuCommand::RackDeleteZone {
                instrument_id,
                zone_id,
            } => {
                let z_idx = self
                    .instrument(instrument_id)
                    .and_then(|i| i.rack.zones.iter().position(|z| z.id == zone_id));
                if let Some(idx) = z_idx {
                    self.rack_ui.zone_cursor = idx;
                }
                self.delete_active_rack_zone(instrument_id)
            }

            // ── Effect ──
            ContextMenuCommand::ToggleEffectBypass { device_id } => {
                self.toggle_effect_bypass(device_id)
            }
            ContextMenuCommand::OpenGrooveBrowser { device_id } => {
                self.detail = Detail::Effect(device_id);
                self.open_groove_browser()
            }
            ContextMenuCommand::AddEffect { channel, kind } => self.apply(Action::AddEffect {
                channel,
                kind: kind.slug().into(),
            }),
            ContextMenuCommand::DeleteEffect { device_id } => self.request_delete_effect(device_id),

            // ── Mixer Channel ──
            ContextMenuCommand::ToggleChannelMute { channel } => {
                self.apply(Action::SetChannelMuted {
                    channel,
                    muted: !self.doc.flags().channel_muted(channel),
                })
            }
            ContextMenuCommand::ToggleChannelSolo { channel } => {
                if channel == ChannelRef::Master {
                    return Ok(Outcome::default());
                }
                self.apply(Action::SetChannelSolo {
                    channel,
                    solo: !self.doc.flags().channel_solo(channel),
                })
            }
            ContextMenuCommand::CreateSend { channel } => {
                self.selected_channel = channel;
                self.begin_workflow(WorkflowKind::Send)
            }
            ContextMenuCommand::RouteChannel { channel } => {
                self.open_graph_route_channel_picker(channel)
            }
            ContextMenuCommand::ClearChannelMeters { channel } => self.apply(Action::ClearMeters {
                channel: Some(channel),
            }),
            ContextMenuCommand::DeleteChannel { channel } => self.request_delete_channel(channel),

            // ── Sample Deck ──
            ContextMenuCommand::SampleAudition {
                instrument_id,
                zone_id,
                module_id,
            } => self.audition_active_sample_slice(instrument_id, zone_id, module_id),
            ContextMenuCommand::SampleDetectTransients {
                instrument_id,
                zone_id,
                module_id,
            } => self.auto_slice_transients(instrument_id, zone_id, module_id),
            ContextMenuCommand::SampleEqualGridSlice {
                instrument_id,
                zone_id,
                module_id,
            } => self.auto_slice_grid(instrument_id, zone_id, module_id),
            ContextMenuCommand::SampleProcess {
                instrument_id,
                zone_id,
                module_id,
                op,
            } => self.apply(Action::ProcessSample {
                instrument: instrument_id,
                zone: zone_id,
                module: module_id,
                edit: op,
            }),
            ContextMenuCommand::SampleBuildPadKit {
                instrument_id,
                zone_id,
                module_id,
            } => self.open_slice_to_kit_picker(instrument_id, zone_id, module_id),
            ContextMenuCommand::SampleWriteRiff {
                instrument_id,
                zone_id,
                module_id,
            } => self.apply(Action::WriteSampleRiffMetadata {
                instrument: instrument_id,
                zone: zone_id,
                module: module_id,
            }),
            ContextMenuCommand::SampleBrowseAssign => self.sample_deck_browse_assign(),

            // ── Bank ──
            ContextMenuCommand::BankOpenPattern { lane_idx, slot_idx } => {
                let Some(lane) = self.doc.project().lanes.get(lane_idx) else {
                    return Ok(Outcome::default());
                };
                let node_id = slot_idx
                    .and_then(|s| lane.launch.get(s))
                    .or_else(|| lane.launch.first())
                    .map(|l| l.node)
                    .or_else(|| lane.placements.first().map(|p| p.node));
                if let Some(id) = node_id {
                    self.select_node(id)?;
                }
                Ok(Outcome::default())
            }
            ContextMenuCommand::BankToggleLaneMute { lane_idx } => {
                let Some(lane_id) = self.doc.project().lanes.get(lane_idx).map(|l| l.id) else {
                    return Ok(Outcome::default());
                };
                self.apply(Action::SetLaneMuted {
                    lane: lane_id,
                    muted: !self.effective_lane_muted(lane_id),
                })
            }
            ContextMenuCommand::BankToggleLaneSolo { lane_idx } => {
                let Some(lane_id) = self.doc.project().lanes.get(lane_idx).map(|l| l.id) else {
                    return Ok(Outcome::default());
                };
                self.apply(Action::SetLaneSolo {
                    lane: lane_id,
                    solo: !self.effective_lane_solo(lane_id),
                })
            }
            ContextMenuCommand::BankAudition { lane_idx, slot_idx } => {
                self.view_state.bank_mode = BankMode::Launch;
                self.view_state.bank_lane_idx = lane_idx;
                if let Some(slot) = slot_idx {
                    self.view_state.bank_launch_idx = slot;
                }
                self.bank_parts_audition_part()
            }

            // ── Graph ──
            ContextMenuCommand::GraphOpenNode {
                is_composition,
                col,
                row,
            } => {
                if is_composition {
                    self.view_state.graph_mode = GraphMode::Composition;
                    self.view_state.composition_col = col;
                    self.view_state.composition_row = row;
                    self.comp_graph_open_target()
                        .unwrap_or_else(|| Ok(Outcome::default()))
                } else {
                    self.view_state.graph_mode = GraphMode::Signal;
                    self.view_state.graph_col = col;
                    self.view_state.graph_row = row;
                    self.signal_graph_open_target()
                        .unwrap_or_else(|| Ok(Outcome::default()))
                }
            }
            ContextMenuCommand::GraphToggleBypass {
                is_composition,
                col,
                row,
            } => self.context_menu_graph_toggle_bypass(is_composition, col, row),

            // ── Macros ──
            ContextMenuCommand::RenameMacro { index } => {
                self.view_state.macro_cursor = usize::from(index);
                self.begin_workflow(WorkflowKind::RenameMacro(index))
            }
            ContextMenuCommand::MacroAddBinding { index } => {
                self.view_state.macro_cursor = usize::from(index);
                self.open_macro_bind_picker(index)
            }
            ContextMenuCommand::MidiLearnMacro { index } => {
                let label = self.param_label(ParamAddress::Macro { index });
                Ok(self.arm_midi_learn_target(
                    MidiTarget::ProjectMacro {
                        slot: usize::from(index),
                    },
                    label,
                ))
            }
            ContextMenuCommand::ClearMacro { index } => self.apply(Action::ClearMacro { index }),

            // ── Shared / Generic ──
            ContextMenuCommand::ResetDeckZoom { deck } => {
                self.apply_pointer_op(crate::PointerOp::ResetDeckZoom { deck })
            }
            ContextMenuCommand::ToggleDeckZoom => {
                self.zoom_active();
                Ok(Outcome::default())
            }
            ContextMenuCommand::OpenPalette => {
                self.open_palette(String::new(), None);
                Ok(Outcome::default())
            }
            ContextMenuCommand::OpenHelp => {
                self.help_ui.overlay_scroll = 0;
                self.input.mode = Mode::Help;
                Ok(Outcome::default())
            }
        }
    }

    fn duplicate_section_instance(&mut self, instance_id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let inst = project
            .instance(instance_id)
            .context("Section instance missing")?;
        let sec = project.section(inst.section).context("Section missing")?;
        let next_start = inst
            .start_step
            .checked_add(sec.length_steps)
            .context("Duplicated section exceeds timeline range")?;
        let next_end = next_start
            .checked_add(sec.length_steps)
            .context("Duplicated section exceeds timeline range")?;
        let end_bar = project.bar_map().bars_covering(u64::from(next_end));
        ensure!(
            end_bar <= MAX_BARS,
            "Duplicated section exceeds the {MAX_BARS}-bar arrangement limit"
        );
        self.apply(Action::PlaceSection {
            section: inst.section,
            start_step: next_start,
        })
    }

    fn context_menu_toggle_pin_module(
        &mut self,
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    ) -> Result<Outcome> {
        let inst = self
            .instrument(instrument_id)
            .context("Instrument missing")?;
        if let Some(pin_idx) = inst.rack.panel_pins.iter().position(|pin| {
            matches!(
                pin.target,
                InstrumentParam::Module {
                    zone: z,
                    module: m,
                    ..
                } if z == zone_id && m == module_id
            )
        }) {
            return self.apply(Action::RackUnpinControl {
                instrument: instrument_id,
                index: pin_idx,
            });
        }
        let zone = inst.rack.zone(zone_id).context("Zone missing")?;
        let module = zone.module(module_id).context("Module missing")?;
        let param = module
            .kind
            .tag()
            .params()
            .iter()
            .copied()
            .find(|p| p.is_automatable())
            .context("Module has no pinnable parameters")?;
        let target = InstrumentParam::Module {
            zone: zone_id,
            module: module_id,
            param,
        };
        let label = self.default_pin_label(&inst.rack, target);
        self.apply(Action::RackPinControl {
            instrument: instrument_id,
            pin: PanelPin { label, target },
        })
    }

    fn context_menu_graph_toggle_bypass(
        &mut self,
        is_composition: bool,
        col: usize,
        row: usize,
    ) -> Result<Outcome> {
        if is_composition {
            self.view_state.graph_mode = GraphMode::Composition;
            self.view_state.composition_col = col;
            self.view_state.composition_row = row;
            if let Some(crate::view::CompositionTarget::Node(node_id)) =
                self.selected_composition_target()
            {
                if let Some(node) = self.node(node_id) {
                    if let NodeBody::Apply { op, bypassed, .. } = &node.body {
                        if op.can_bypass() {
                            return self.apply(Action::SetNodeBypass {
                                node: node_id,
                                bypassed: !bypassed,
                            });
                        }
                        self.status = format!("{} cannot be bypassed", op.label());
                        return Ok(Outcome::default());
                    }
                }
            }
            self.status = "Select a bypassable transform node".into();
            return Ok(Outcome::default());
        }

        self.view_state.graph_mode = GraphMode::Signal;
        self.view_state.graph_col = col;
        self.view_state.graph_row = row;
        match self.selected_graph_target() {
            Some(crate::view::GraphTarget::Effect(device_id)) => {
                self.toggle_effect_bypass(device_id)
            }
            Some(crate::view::GraphTarget::Channel(channel)) => {
                self.apply(Action::SetChannelMuted {
                    channel,
                    muted: !self.doc.flags().channel_muted(channel),
                })
            }
            Some(crate::view::GraphTarget::Lane(lane)) => self.apply(Action::SetLaneMuted {
                lane,
                muted: !self.effective_lane_muted(lane),
            }),
            _ => {
                self.status =
                    "Select an Effect, Channel, or Lane node to toggle bypass/mute".into();
                Ok(Outcome::default())
            }
        }
    }

    fn apply_pattern_quick_transform(
        &mut self,
        node_id: Id,
        op: PatternQuickTransform,
    ) -> Result<Outcome> {
        let mut node = self.node(node_id).context("Pattern node missing")?.clone();
        let scale_len = self.doc.project().scale.len().max(1) as i16;
        let label = match (&mut node.body, op) {
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::Transpose(semi),
            ) => {
                let shift_pitch = |p: &mut Pitch| match p {
                    Pitch::Midi(m) => {
                        *m = (*m as i16 + i16::from(semi)).clamp(0, 127) as u8;
                    }
                    Pitch::Degree { degree, .. } => {
                        let octaves = i16::from(semi) / 12;
                        if octaves != 0 {
                            *degree = degree
                                .saturating_add(octaves.saturating_mul(scale_len))
                                .clamp(-63, 63);
                        } else {
                            *degree = degree.saturating_add(i16::from(semi)).clamp(-63, 63);
                        }
                    }
                };
                for ev in events.iter_mut() {
                    shift_pitch(&mut ev.pitch);
                    for tone in &mut ev.chord {
                        shift_pitch(&mut tone.pitch);
                    }
                }
                let _ = length_steps;
                format!("Transposed '{}' {semi:+} st", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::Reverse,
            ) => {
                let len = (*length_steps).max(1);
                for ev in events.iter_mut() {
                    ev.step = len.saturating_sub(1).saturating_sub(ev.step.min(len - 1));
                }
                events.sort_by(|a, b| {
                    a.step
                        .cmp(&b.step)
                        .then_with(|| a.offset.total_cmp(&b.offset))
                });
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Notes { events, .. }, PatternQuickTransform::Invert) => {
                if let Some(pivot) = events.first().map(|e| self.editing_midi_of(e.pitch)) {
                    let invert_pitch = |p: &mut Pitch| {
                        let m = self.editing_midi_of(*p);
                        let mirrored = (i16::from(pivot) * 2 - i16::from(m)).clamp(0, 127) as u8;
                        *p = Pitch::Midi(mirrored);
                    };
                    for ev in events.iter_mut() {
                        invert_pitch(&mut ev.pitch);
                        for tone in &mut ev.chord {
                            invert_pitch(&mut tone.pitch);
                        }
                    }
                }
                format!("Inverted '{}'", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::DoubleLength,
            ) => {
                let old_len = (*length_steps).max(1);
                let new_len = old_len.saturating_mul(2);
                ensure!(
                    new_len as usize <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let extra: Vec<NoteEvent> = events
                    .iter()
                    .map(|e| {
                        let mut c = e.clone();
                        c.step = c.step.saturating_add(old_len);
                        c
                    })
                    .collect();
                events.extend(extra);
                *length_steps = new_len;
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::HalveLength,
            ) => {
                let new_len = (*length_steps / 2).max(1);
                events.retain(|e| e.step < new_len);
                *length_steps = new_len;
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::Reverse) => {
                steps.reverse();
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::Invert) => {
                for hit in steps.iter_mut() {
                    *hit = !*hit;
                }
                format!("Inverted '{}'", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::DoubleLength) => {
                let new_len = steps.len().saturating_mul(2);
                ensure!(
                    new_len <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let copy = steps.clone();
                steps.extend(copy);
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::HalveLength) => {
                let new_len = (steps.len() / 2).max(1);
                steps.truncate(new_len);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::Reverse) => {
                let len = (*period).max(1);
                for pt in points.iter_mut() {
                    pt.step = len.saturating_sub(1).saturating_sub(pt.step.min(len - 1));
                }
                points.sort_by_key(|p| p.step);
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Values { unit, points, .. }, PatternQuickTransform::Invert) => {
                for pt in points.iter_mut() {
                    pt.value = match unit {
                        ValueUnit::Normalized => (1.0 - pt.value).clamp(0.0, 1.0),
                        ValueUnit::Degrees => (-pt.value).clamp(-63.0, 63.0),
                    };
                }
                format!("Inverted '{}'", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::DoubleLength) => {
                let old_len = (*period).max(1);
                let new_len = old_len.saturating_mul(2);
                ensure!(
                    new_len as usize <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let extra: Vec<ValuePoint> = points
                    .iter()
                    .map(|p| ValuePoint {
                        step: p.step.saturating_add(old_len),
                        value: p.value,
                    })
                    .collect();
                points.extend(extra);
                *period = new_len;
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::HalveLength) => {
                let new_len = (*period / 2).max(1);
                points.retain(|p| p.step < new_len);
                if points.is_empty() {
                    points.push(ValuePoint {
                        step: 0,
                        value: 0.0,
                    });
                }
                *period = new_len;
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (_, PatternQuickTransform::Transpose(semi))
                if self.doc.project().node_type(node_id).ok() == Some(NodeType::Notes) =>
            {
                if let Some(pid) = self.selected_placement {
                    return self.apply(Action::Wrap {
                        site: ChainSite::Placement(pid),
                        transform: TransformOp::Transpose {
                            semitones: i16::from(semi),
                        },
                        side: Vec::new(),
                        name: None,
                    });
                }
                bail!("Open a literal Notes pattern (or select a placement) to transpose");
            }
            _ => bail!("Quick transform applies to literal Notes, Rhythm, or Values patterns"),
        };

        self.commit(vec![Edit::PutNode { node }], label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{ContextMenuItemKindView, OverlayView};
    use cadence_core::material::Project;
    use cadence_core::runtime::AudioSnapshot;
    use std::collections::HashSet;
    use std::path::PathBuf;

    fn demo_app() -> App {
        App::new_in_memory(Project::demo(), PathBuf::from("context_menu_test.json")).unwrap()
    }

    fn assert_page_invariants(page: &ContextMenuPage, path: &str) {
        assert!(
            !page.entries.is_empty(),
            "{path}: context menu page must contain at least one entry"
        );
        let mut seen = HashSet::new();
        for entry in &page.entries {
            if let Some(tag) = entry.tag {
                assert!(
                    !RESERVED_NAV_TAGS.contains(&tag),
                    "{path}: entry '{}' uses reserved navigation tag {tag:?}",
                    entry.label
                );
                assert!(
                    is_safe_mnemonic(tag),
                    "{path}: entry '{}' uses unsafe mnemonic tag {tag:?}",
                    entry.label
                );
                assert!(
                    seen.insert(tag),
                    "{path}: duplicate mnemonic tag {tag:?} on entry '{}'",
                    entry.label
                );
            }
            if let ContextMenuEntryKind::SubMenu { title, entries } = &entry.kind {
                let child = ContextMenuPage {
                    title: title.clone(),
                    subtitle: None,
                    entries: entries.clone(),
                    cursor: 0,
                };
                assert_page_invariants(&child, &format!("{path} > {title}"));
            }
        }
    }

    #[test]
    fn all_context_menu_builders_have_safe_unique_mnemonics_and_full_coverage() {
        let mut app = demo_app();

        // Ensure we have all 8 effect kinds (4 per channel max) and all addable Rack modules.
        let ch0_id = app.project().mixer.channels[0].id;
        let ch0_ref = ChannelRef::Channel(ch0_id);
        let mut effect_targets = Vec::new();
        for (idx, kind) in EFFECT_MENU_ORDER.iter().copied().enumerate() {
            let target_ch = if idx < 4 { ch0_ref } else { ChannelRef::Master };
            app.apply(Action::AddEffect {
                channel: target_ch,
                kind: kind.slug().into(),
            })
            .unwrap();
            let dev_id = match target_ch {
                ChannelRef::Channel(cid) => app.channel(cid).unwrap().inserts.last().unwrap().id,
                ChannelRef::Master => app.project().mixer.master.inserts.last().unwrap().id,
            };
            effect_targets.push((target_ch, dev_id));
        }

        let inst_id = app.project().instruments[0].id;
        let zone_id = app.instrument(inst_id).unwrap().rack.zones[0].id;
        for kind in ModuleKindTag::ADDABLE {
            app.apply(Action::RackAddModule {
                instrument: inst_id,
                zone: zone_id,
                kind: *kind,
                name: None,
            })
            .unwrap();
        }
        let module_ids: Vec<u16> = app
            .instrument(inst_id)
            .unwrap()
            .rack
            .zone(zone_id)
            .unwrap()
            .modules
            .iter()
            .map(|m| m.id)
            .collect();
        let cable_id = app
            .instrument(inst_id)
            .unwrap()
            .rack
            .zone(zone_id)
            .unwrap()
            .cables[0]
            .id;

        let lane = &app.project().lanes[0];
        let lane_id = lane.id;
        let pl = &lane.placements[0];
        let placement_id = pl.id;
        let start_step = pl.start_step.max(0) as u32;
        let node_id = pl.node;
        let instance_id = app.project().instances[0].id;

        let mut targets = vec![
            ContextMenuTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            },
            ContextMenuTarget::ArrangeLane { lane_id },
            ContextMenuTarget::ArrangeSection { instance_id },
            ContextMenuTarget::PatternStep { node_id, step: 0 },
            ContextMenuTarget::RackCable {
                instrument_id: inst_id,
                zone_id,
                cable_id,
            },
            ContextMenuTarget::RackZone {
                instrument_id: inst_id,
                zone_id,
            },
            ContextMenuTarget::MixerChannel { channel: ch0_ref },
            ContextMenuTarget::MixerChannel {
                channel: ChannelRef::Master,
            },
            ContextMenuTarget::Sample {
                instrument_id: inst_id,
                zone_id,
                module_id: module_ids[0],
                slice_index: Some(0),
            },
            ContextMenuTarget::Bank {
                lane_idx: 0,
                slot_idx: Some(0),
            },
            ContextMenuTarget::GraphNode {
                is_composition: false,
                col: 0,
                row: 0,
            },
            ContextMenuTarget::GraphNode {
                is_composition: true,
                col: 0,
                row: 0,
            },
            ContextMenuTarget::MacroSlot { index: 0 },
            ContextMenuTarget::DeckGeneric {
                deck: DeckKind::Take,
            },
        ];
        for module_id in module_ids {
            targets.push(ContextMenuTarget::RackModule {
                instrument_id: inst_id,
                zone_id,
                module_id,
            });
        }
        for (channel, device_id) in effect_targets {
            targets.push(ContextMenuTarget::Effect { channel, device_id });
        }

        for target in targets {
            let page = app.build_context_menu_page(target);
            assert_page_invariants(&page, &format!("{target:?}"));
        }
    }

    #[test]
    fn semicolon_opens_context_menu_across_all_decks_and_restores_prior_mode() {
        let mut app = demo_app();

        for deck in [
            DeckKind::Arrange,
            DeckKind::Pattern,
            DeckKind::Mixer,
            DeckKind::Instrument,
            DeckKind::Bank,
            DeckKind::Graph,
            DeckKind::Macros,
            DeckKind::Take,
            DeckKind::Midi,
        ] {
            app.open_deck(deck).unwrap();
            assert_eq!(app.mode_name(), "NORMAL");
            app.press_keys([";"]).unwrap();
            assert_eq!(
                app.mode_name(),
                "CONTEXT MENU",
                "`;` must open Context Menu on {deck:?}"
            );
            assert!(app.context_menu().is_some());
            app.press_keys(["Esc"]).unwrap();
            assert_eq!(
                app.mode_name(),
                "NORMAL",
                "`Esc` must restore NORMAL on {deck:?}"
            );
        }

        // Open from Mode::Edit on Mixer, close with `;` -> restores EDIT cleanly.
        app.open_deck(DeckKind::Mixer).unwrap();
        app.press_keys(["e"]).unwrap();
        assert_eq!(app.mode_name(), "EDIT");
        app.press_keys([";"]).unwrap();
        assert_eq!(app.mode_name(), "CONTEXT MENU");
        app.press_keys([";"]).unwrap();
        assert_eq!(
            app.mode_name(),
            "EDIT",
            "closing Context Menu with `;` must restore prior EDIT mode"
        );
    }

    #[test]
    fn context_menu_keyboard_navigation_submenus_mnemonics_scrub_reset_and_undo() {
        let mut app = demo_app();
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        app.open_deck(DeckKind::Mixer).unwrap();
        app.apply(Action::SelectChannel { channel: ch }).unwrap();

        let gain_addr = ParamAddress::Channel {
            channel: ch,
            param: ChannelParam::Gain,
        };
        let gain_before = app.read_param_native(gain_addr).unwrap();
        let rev_before = app.revision();

        // Open Mixer Channel menu via `;`.
        app.press_keys([";"]).unwrap();
        assert_eq!(app.mode_name(), "CONTEXT MENU");

        // Unhandled Ctrl and Alt keys must NOT trigger mnemonics (e.g. `m` Toggle Mute).
        assert!(!app.flags().channel_muted(ch));
        app.handle_script_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::CONTROL))
            .unwrap();
        app.handle_script_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT))
            .unwrap();
        assert_eq!(app.mode_name(), "CONTEXT MENU");
        assert!(!app.flags().channel_muted(ch));

        // 1-char mnemonic `s` immediately pushes the `Sculpt Strip` submenu.
        app.press_keys(["s"]).unwrap();
        assert_eq!(app.mode_name(), "CONTEXT MENU");
        assert_eq!(app.context_menu().unwrap().stack.len(), 2);

        // Cursor 0 is Fader ParamBar: `l` nudges up, `L` nudges coarse up, `Alt+l` nudges fine.
        app.press_keys(["l"]).unwrap();
        let gain_after_l = app.read_param_native(gain_addr).unwrap();
        assert!(gain_after_l > gain_before, "l must increase Fader gain");

        app.handle_script_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::ALT))
            .unwrap();
        let gain_after_alt_h = app.read_param_native(gain_addr).unwrap();
        assert!(
            gain_after_alt_h < gain_after_l,
            "Alt+h must perform fine downward scrub on Fader"
        );

        // `Backspace` resets focused ParamBar to default (unity 1.0).
        app.press_keys(["L"]).unwrap();
        let gain_high = app.read_param_native(gain_addr).unwrap();
        assert!((gain_high - 1.0).abs() > 0.05);
        app.press_keys(["Backspace"]).unwrap();
        assert!(
            (app.read_param_native(gain_addr).unwrap() - 1.0).abs() < 1e-4,
            "Backspace on ParamBar must reset Fader to unity default"
        );

        // `j` moves to Pan (index 1); `Enter` opens unified exact Mode::ValueInput and `Esc` returns to the open menu.
        app.press_keys(["j", "Enter"]).unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "CONTEXT MENU");
        assert_eq!(app.context_menu().unwrap().stack.len(), 2);

        // On a ParamBar, `h` scrubs rather than pops; Backspace resets, so test pop on `Add Insert FX`.
        app.press_keys(["Esc", ";", "f"]).unwrap();
        assert_eq!(app.context_menu().unwrap().stack.len(), 2);
        app.press_keys(["h"]).unwrap();
        assert_eq!(
            app.context_menu().unwrap().stack.len(),
            1,
            "`h` on a non-ParamBar submenu row must pop back to parent page"
        );

        // 1-char mnemonic `m` executes Toggle Mute and closes cleanly.
        app.press_keys(["m"]).unwrap();
        assert_eq!(app.mode_name(), "NORMAL");
        assert!(app.flags().channel_muted(ch));

        // Undo stack recorded edits cleanly.
        assert!(app.revision() > rev_before);
    }

    #[test]
    fn context_menu_view_projects_live_macro_driver_badges_and_norm() {
        let mut app = demo_app();
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        let gain_addr = ParamAddress::Channel {
            channel: ch,
            param: ChannelParam::Gain,
        };
        app.apply(Action::BindMacro {
            index: 0,
            target: gain_addr,
            min: 0.2,
            max: 0.8,
        })
        .unwrap();
        app.apply(Action::SetMacro {
            index: 0,
            value: 0.5,
        })
        .unwrap();

        app.open_context_menu(
            ContextMenuTarget::MixerChannel { channel: ch },
            ContextMenuOrigin::Pointer { x: 240.0, y: 180.0 },
        );
        app.press_keys(["s"]).unwrap();

        let snap = AudioSnapshot::default();
        let fv = app.frame_view(&snap, "ready");
        let Some(OverlayView::ContextMenu(cm)) = fv.overlay else {
            panic!("expected OverlayView::ContextMenu");
        };
        assert_eq!(cm.anchor, Some((240.0, 180.0)));
        assert!(cm.can_go_back);
        assert_eq!(cm.breadcrumb.len(), 2);

        let ContextMenuItemKindView::ParamBar {
            norm,
            driver_badge,
            automated,
            ..
        } = &cm.entries[0].kind
        else {
            panic!("expected Fader ParamBar at index 0");
        };
        assert!(
            (*norm - 0.5).abs() < 0.02,
            "expected macro-driven norm ~0.5, got {norm}"
        );
        assert!(*automated);
        assert_eq!(driver_badge.as_deref(), Some("M1"));
    }
}
