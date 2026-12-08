//! Unified tethered Capsule Radial engine (`OverlayView::Radial`) uniting element Sculpt
//! parameter sliders + contextual Actions (`;` / `Right-Click`), per-parameter `;` bind
//! sub-rings (`Assign Macro ▸`, `MIDI Learn`, `Modulation Curve ▸`), and global leader
//! radials (`g`, `t`, `z`, `v`, `Alt+Enter` Stage, `m` Interpolation).

mod builders;
mod exec;
mod leaders;

use crate::drafts::WorkflowKind;
use crate::layout::DeckKind;
use crate::{ArrangeView, SampleEditOp, StageChoice};
use cadence_core::material::Id;
use cadence_core::mixer::{ChannelRef, EffectKindTag};
use cadence_core::params::{ParamAddress, ValueMode};
use cadence_core::rack::ModuleKindTag;

/// Hard maximum capsule petals rendered on any single radial ring.
/// Lists exceeding 8 items automatically chunk into 7 primary petals + a `"More ▸"` sub-ring.
pub const MAX_RADIAL_PETALS: usize = 8;

/// Keys reserved for radial grammar (`0` reset, `=` exact entry, `;` bind/close, `Space` activate,
/// `j`/`k` cycle, `h`/`l` fine scrub, `H`/`L` coarse scrub) and never assigned as petal `SafeTag`s.
pub const RESERVED_RADIAL_TAGS: [char; 12] =
    ['0', '=', ';', ' ', 'h', 'j', 'k', 'l', 'H', 'J', 'K', 'L'];

/// Fine normalized scrub delta used by `Alt+h`/`Alt+l` (`Alt+Left`/`Alt+Right`) on continuous
/// parameter capsules.
pub(crate) const FINE_SCRUB_NORM_STEP: f32 = 0.005;

/// Ordered pool of safe single-character mnemonics for dynamically generated petals
/// (digits `1`–`9` — strictly excluding `0` — followed by safe lowercase letters).
pub(crate) const DYNAMIC_PETAL_TAGS: &[char] = &[
    '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'i', 'm', 'n',
    'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

const OVERFLOW_CANDIDATE_TAGS: &[char] = &['>', '.', 'm', 'M', 'n', '9', '8', '7'];

/// True when `tag` is safe to assign as a 1-character mnemonic inside an element/sculpt radial ring.
#[inline]
pub const fn is_safe_radial_tag(tag: char) -> bool {
    !matches!(
        tag,
        '0' | '=' | ';' | ' ' | 'h' | 'j' | 'k' | 'l' | 'H' | 'J' | 'K' | 'L'
    ) && !tag.is_control()
}

/// Validated 1-character mnemonic tag enforcing [`RESERVED_RADIAL_TAGS`] at construction time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SafeTag(char);

impl SafeTag {
    /// Construct a validated mnemonic tag, returning `None` for reserved radial grammar keys.
    #[inline]
    pub const fn new(c: char) -> Option<Self> {
        if is_safe_radial_tag(c) {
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

#[inline]
pub(crate) fn dynamic_petal_tag(idx: usize) -> Option<char> {
    DYNAMIC_PETAL_TAGS.get(idx).copied()
}

/// How the active radial menu was summoned (controls viewport anchoring in the GPU renderer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialOrigin {
    /// Summoned from the keyboard (`;`, `g`, `t`, `z`, `v`); anchors over the focused stage.
    Keyboard,
    /// Summoned by pointer right-click at logical viewport coordinates `(x, y)`.
    Pointer { x: f32, y: f32 },
}

/// Global chord leader radials unified onto the Capsule Radial system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RadialLeader {
    Go,
    Transport,
    Window,
    ArrangeViews,
    Stage,
    Interpolation,
}

impl RadialLeader {
    pub const fn mode_name(self) -> &'static str {
        match self {
            Self::Go => "GO",
            Self::Transport => "TRANSPORT",
            Self::Window => "WINDOW",
            Self::ArrangeViews => "ARRANGE VIEWS",
            Self::Stage => "STAGE",
            Self::Interpolation => "INTERPOLATION",
        }
    }
}

/// Authoritative domain entity or global leader targeted by an open Capsule Radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialTarget {
    Leader(RadialLeader),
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
    FocusedParam {
        address: ParamAddress,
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

/// One-click / one-key note-step expression tweaks offered inside the Pattern Note radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternNoteTweak {
    VelocityUp,
    VelocityDown,
    GateUp,
    CycleCondition,
    CycleConditionPrev,
    ProbabilityDown,
    RetriggerUp,
    OffsetFineUp,
}

/// One-click / one-key in-place transforms offered inside the Pattern radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternQuickTransform {
    Transpose(i8),
    Reverse,
    Invert,
    DoubleLength,
    HalveLength,
}

/// Executable semantic action attached to a [`RadialPetalKind::Action`] petal.
#[derive(Clone, Debug, PartialEq)]
pub enum RadialCommand {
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
    EditNodeDefinition {
        node_id: Id,
    },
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
    EnterStepInsert,
    TogglePatternGhosts,
    PatternVoicing {
        op: crate::phrase_bloom::PhraseVoicingOp,
    },
    PatternStackVoice,
    PatternTonnetz {
        op: cadence_core::music::NeoRiemannianOp,
    },
    PatternTieMerge,
    PatternTupletSplit {
        divisor: u8,
    },
    PatternNoteTweak {
        step: usize,
        tweak: PatternNoteTweak,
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

    // ── Macros & Per-Parameter Bindings ──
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
    MidiLearnParam {
        address: ParamAddress,
    },
    BindParamToMacro {
        address: ParamAddress,
        slot: u8,
    },
    AttachModulation {
        address: ParamAddress,
        node: Option<Id>,
    },
    UnlinkAllModulations {
        address: ParamAddress,
    },
    ResetParamDefault {
        address: ParamAddress,
    },
    ExactParamInput {
        address: ParamAddress,
    },

    // ── Global Leader Commands (`g`, `t`, `z`, `v`, Stage, Interpolation) ──
    GoDeck(DeckKind),
    EnterJam,
    OpenFileHub,
    OpenLinksMenu,
    OpenSongProperties,
    OpenSettings,
    FollowSource,
    NavigateEdge {
        end: bool,
    },
    TransportToggleFollow,
    TransportCueBar,
    TransportLoopSection,
    TransportClearLoop,
    TransportCancelAllPending,
    TransportCycleLaunchBoundary,
    TransportOpenCyclePicker,
    TransportToggleEditTiming,
    TransportCycleEndRule,
    TransportStop,
    TransportToggleTakeArmed,
    TransportRestartLoop,
    TransportToggleAudioRecord,
    TransportOpenRecordDialog,
    TransportCycleInputMonitor,
    TransportCueCursor {
        play: bool,
    },
    TransportClearMeters,
    TransportOpenBounceDialog,
    WindowCycleFocus,
    WindowZoomActive,
    WindowTogglePin,
    WindowCloseDeck,
    WindowOnlyDeck,
    WindowFocusDir(crate::layout::Direction),
    WindowZoomView(i8),
    WindowZoomViewReset,
    WindowLayoutPreset(u8),
    SetArrangeView(ArrangeView),
    FinishStaging(StageChoice),
    SetValueInterpolation(Option<ValueMode>),

    // ── Shared / Generic ──
    BeginWorkflow(WorkflowKind),
    ResetDeckZoom {
        deck: DeckKind,
    },
    ToggleDeckZoom,
    OpenPalette,
    OpenHelp,
}

/// Semantic kind of one petal on a [`RadialRing`].
#[derive(Clone, Debug, PartialEq)]
pub enum RadialPetalKind {
    Action {
        command: RadialCommand,
        badge: Option<String>,
        destructive: bool,
    },
    SubRing {
        title: String,
        petals: Vec<RadialPetal>,
    },
    Sculpt {
        address: ParamAddress,
        label_override: Option<String>,
        disabled: bool,
    },
}

/// One petal on a [`RadialRing`] (`<= 8` petals per ring).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialPetal {
    pub tag: Option<char>,
    pub label: String,
    pub kind: RadialPetalKind,
}

impl RadialPetal {
    pub fn action(
        tag: char,
        label: impl Into<String>,
        command: RadialCommand,
        badge: Option<String>,
        destructive: bool,
    ) -> Self {
        Self {
            tag: SafeTag::new(tag).map(SafeTag::as_char),
            label: label.into(),
            kind: RadialPetalKind::Action {
                command,
                badge,
                destructive,
            },
        }
    }

    /// Construct an action petal inside a global leader radial where non-sculpt chord tags
    /// (such as `h`/`j`/`k`/`l`, `0`, `=`) remain valid 2-key muscle-memory leader bindings.
    pub(crate) fn leader_action(
        tag: char,
        label: impl Into<String>,
        command: RadialCommand,
        badge: Option<String>,
    ) -> Self {
        Self {
            tag: (!tag.is_control() && tag != ' ').then_some(tag),
            label: label.into(),
            kind: RadialPetalKind::Action {
                command,
                badge,
                destructive: false,
            },
        }
    }

    pub fn subring(
        tag: char,
        label: impl Into<String>,
        title: impl Into<String>,
        petals: Vec<RadialPetal>,
    ) -> Self {
        let title_str = title.into();
        let capped = cap_petals_with_overflow(petals, &title_str);
        Self {
            tag: SafeTag::new(tag).map(SafeTag::as_char),
            label: label.into(),
            kind: RadialPetalKind::SubRing {
                title: title_str,
                petals: capped,
            },
        }
    }

    pub(crate) fn leader_subring(
        tag: char,
        label: impl Into<String>,
        title: impl Into<String>,
        petals: Vec<RadialPetal>,
    ) -> Self {
        let title_str = title.into();
        let capped = cap_petals_with_overflow_raw(petals, &title_str, true);
        Self {
            tag: (!tag.is_control() && tag != ' ').then_some(tag),
            label: label.into(),
            kind: RadialPetalKind::SubRing {
                title: title_str,
                petals: capped,
            },
        }
    }

    pub fn sculpt(
        tag: Option<char>,
        label: impl Into<String>,
        address: ParamAddress,
        label_override: Option<String>,
        disabled: bool,
    ) -> Self {
        Self {
            tag: tag.and_then(SafeTag::new).map(SafeTag::as_char),
            label: label.into(),
            kind: RadialPetalKind::Sculpt {
                address,
                label_override,
                disabled,
            },
        }
    }
}

/// Recursively cap `petals` to [`MAX_RADIAL_PETALS`] (`8`), chunking overflow items into
/// a `"More"` sub-ring with a non-colliding `SafeTag`.
pub fn cap_petals_with_overflow(petals: Vec<RadialPetal>, more_title: &str) -> Vec<RadialPetal> {
    cap_petals_with_overflow_raw(petals, more_title, false)
}

fn cap_petals_with_overflow_raw(
    mut petals: Vec<RadialPetal>,
    more_title: &str,
    allow_leader_tags: bool,
) -> Vec<RadialPetal> {
    // First ensure all existing child sub-rings are recursively capped and deduplicated.
    for p in &mut petals {
        if let RadialPetalKind::SubRing { title, petals: sub } = &mut p.kind {
            let taken = std::mem::take(sub);
            *sub = cap_petals_with_overflow_raw(taken, title, allow_leader_tags);
        }
    }
    if petals.len() > MAX_RADIAL_PETALS {
        let keep = MAX_RADIAL_PETALS - 1;
        let overflow = petals.split_off(keep);
        let next_title = format!("{more_title} · MORE");
        let capped_overflow =
            cap_petals_with_overflow_raw(overflow, &next_title, allow_leader_tags);
        let used: Vec<char> = petals.iter().filter_map(|p| p.tag).collect();
        let more_tag = OVERFLOW_CANDIDATE_TAGS
            .iter()
            .copied()
            .chain(DYNAMIC_PETAL_TAGS.iter().copied())
            .filter(|&c| allow_leader_tags || is_safe_radial_tag(c))
            .find(|c| !used.contains(c));
        petals.push(RadialPetal {
            tag: more_tag,
            label: "More".into(),
            kind: RadialPetalKind::SubRing {
                title: next_title,
                petals: capped_overflow,
            },
        });
    }
    dedup_ring_tags(&mut petals, allow_leader_tags);
    petals
}

fn dedup_ring_tags(petals: &mut [RadialPetal], allow_leader_tags: bool) {
    let mut used: Vec<char> = Vec::with_capacity(petals.len());
    for petal in petals.iter_mut() {
        let valid = petal
            .tag
            .filter(|&c| (allow_leader_tags || is_safe_radial_tag(c)) && !used.contains(&c));
        if let Some(c) = valid {
            used.push(c);
            petal.tag = Some(c);
        } else {
            let fallback = DYNAMIC_PETAL_TAGS
                .iter()
                .copied()
                .filter(|&c| allow_leader_tags || is_safe_radial_tag(c))
                .find(|c| !used.contains(c));
            if let Some(c) = fallback {
                used.push(c);
            }
            petal.tag = fallback;
        }
    }
}

/// One active ring level inside [`RadialMenuState`]'s sub-ring navigation stack.
#[derive(Clone, Debug, PartialEq)]
pub struct RadialRing {
    pub title: String,
    pub subtitle: Option<String>,
    pub petals: Vec<RadialPetal>,
    pub cursor: usize,
}

impl RadialRing {
    pub fn new(
        title: impl Into<String>,
        subtitle: Option<String>,
        petals: Vec<RadialPetal>,
    ) -> Self {
        let title_str = title.into();
        let capped = cap_petals_with_overflow(petals, &title_str);
        Self {
            title: title_str,
            subtitle,
            petals: capped,
            cursor: 0,
        }
    }

    pub(crate) fn new_leader(
        title: impl Into<String>,
        subtitle: Option<String>,
        petals: Vec<RadialPetal>,
    ) -> Self {
        let title_str = title.into();
        let capped = cap_petals_with_overflow_raw(petals, &title_str, true);
        Self {
            title: title_str,
            subtitle,
            petals: capped,
            cursor: 0,
        }
    }

    #[inline]
    pub fn clamped_cursor(&self) -> usize {
        if self.petals.is_empty() {
            0
        } else {
            self.cursor.min(self.petals.len() - 1)
        }
    }

    #[inline]
    pub fn focused_petal(&self) -> Option<&RadialPetal> {
        self.petals.get(self.clamped_cursor())
    }

    #[inline]
    pub fn has_sculpt_petals(&self) -> bool {
        self.petals
            .iter()
            .any(|p| matches!(p.kind, RadialPetalKind::Sculpt { .. }))
    }
}

/// Retained controller state for an open Capsule Radial (`ActiveOverlay::Radial`).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialMenuState {
    pub target: RadialTarget,
    pub origin: RadialOrigin,
    pub stack: Vec<RadialRing>,
}

impl RadialMenuState {
    #[inline]
    pub fn leader(&self) -> Option<RadialLeader> {
        match self.target {
            RadialTarget::Leader(l) => Some(l),
            _ => None,
        }
    }

    #[inline]
    pub fn mode_name(&self) -> &'static str {
        match self.leader() {
            Some(l) => l.mode_name(),
            None => "RADIAL",
        }
    }

    #[inline]
    pub fn active_ring(&self) -> Option<&RadialRing> {
        self.stack.last()
    }

    #[inline]
    pub fn active_ring_mut(&mut self) -> Option<&mut RadialRing> {
        self.stack.last_mut()
    }

    #[inline]
    pub fn can_go_back(&self) -> bool {
        self.stack.len() > 1
    }

    /// Breadcrumb trail of ring titles from root to active sub-ring.
    pub fn breadcrumb(&self) -> Vec<String> {
        self.stack.iter().map(|r| r.title.clone()).collect()
    }

    /// Crown title string joined by `" › "` across nested sub-rings.
    pub fn crown_title(&self) -> String {
        self.breadcrumb().join(" › ")
    }
}
