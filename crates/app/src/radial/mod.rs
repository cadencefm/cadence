//! `{h, j, k, l}`-free Radial-Chord engine (`RadialSession`, `PetalTag`, `SculptTarget`,
//! and `RadialStepOutcome`).

pub mod global_menus;
pub mod leaf_menus;
pub mod lens_menus;
pub mod menus;
pub mod topology_menus;

use crate::document::CoalesceKey;
use crate::keys::{CompassDir, KeyCode, KeyEvent, KeyModifiers};
use anyhow::Result;
use cadence_core::graph::{
    ClusterEndpoint, GroupId, GroupScope, InPort, NodeBody, NodeId, OutPort, ParamId, ParamTarget,
    PitchSpec, Project, SafeTag, ScoreEdge, ScoreTransition, SectionDelta, ValueScale, WireId,
    WirePayload,
};

/// Maximum petals shown simultaneously on any radial ring (enforces composable 4–8 petal sub-rings).
pub const MAX_RADIAL_PETALS: usize = 8;
/// Primary single-character lowercase Flash tag capacity before extending into 2-char prefixes (`sa`, `sb`, …).
pub const FLASH_SINGLE_CHAR_CAP: usize = 20;
/// Reserved `{h, j, k, l}`-free lowercase lead characters used for 2-char Flash tags (`sa..sz`, `qa..qz`, `za..zz`).
pub const FLASH_TWO_CHAR_PREFIXES: [char; 3] = ['s', 'q', 'z'];

/// `{h, j, k, l}`-free radial petal tag (`SafeTag`, or explicit `,` in `g`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetalTag {
    Safe(SafeTag),
    Comma,
}

impl PetalTag {
    #[inline]
    pub const fn as_char(self) -> char {
        match self {
            Self::Safe(t) => t.as_char(),
            Self::Comma => ',',
        }
    }

    #[inline]
    pub fn badge(self) -> String {
        self.as_char().to_string()
    }

    #[inline]
    pub const fn from_key_char(ch: char) -> Option<Self> {
        if ch == ',' {
            return Some(Self::Comma);
        }
        if ch.is_ascii_lowercase() {
            match SafeTag::from_char(ch) {
                Some(t) => Some(Self::Safe(t)),
                None => None,
            }
        } else {
            None
        }
    }
}

/// Starter rig templates offered when attaching on an empty project (`--empty`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StarterRigKind {
    SynthVoice,
    SamplerVoice,
    DrumKit,
}

/// Target context for composable `Transform >` / `Audio >` splice & attach sub-rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubRingAttachTarget {
    Splice(WireId),
    Attach { hub: NodeId, dir: CompassDir },
}

/// Composable sub-ring definitions keeping every visible radial ring within 4–8 petals.
#[derive(Clone, Debug, PartialEq)]
pub enum SubRingKind {
    Sections,
    ScoreJump {
        wire: WireId,
    },
    TransformPitch {
        target: SubRingAttachTarget,
    },
    TransformTime {
        target: SubRingAttachTarget,
    },
    TransformCombine {
        target: SubRingAttachTarget,
    },
    AudioSpaceMod {
        target: SubRingAttachTarget,
    },
    AudioDynamicsBuses {
        target: SubRingAttachTarget,
    },
    StarterRigs {
        hub: NodeId,
    },
    SectionKey {
        section: NodeId,
    },
    SectionDeltas {
        section: NodeId,
    },
    NotePitchChords {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    PolySettings {
        group: GroupId,
    },
    SpliceForWire {
        wire: WireId,
    },
    BusSends {
        bus: NodeId,
    },
    BusInserts {
        bus: NodeId,
    },
    InlineInsertOps {
        insert: NodeId,
    },
    PhraseVoicing {
        node: NodeId,
        tick: u32,
    },
    PhraseArticulation {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    PhraseSplitTuplet {
        node: NodeId,
        tick: u32,
    },
    OrbitSwapPart {
        section: NodeId,
        current_part: NodeId,
    },
    SamplerRegion {
        node: NodeId,
        slice_index: Option<usize>,
        total_frames: usize,
    },
    SamplerSlices {
        node: NodeId,
    },
    SamplerBufferOps {
        node: NodeId,
        total_frames: usize,
    },
    NodeModulators {
        node: NodeId,
    },
    MorePetals {
        title: String,
        petals: Vec<RadialPetal>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetRequest {
    Settings,
    Devices,
    SampleBrowser { target_sampler: Option<NodeId> },
    PresetBrowser,
    FileHub,
    SongProperties,
    TakeJournal,
    CommandPalette,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteSculptField {
    Velocity,
    Gate,
    Probability,
    Ratchet,
    Octave,
    Micro,
    Slide,
    ChordVoicing,
    PitchMode,
    Degree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurvePointSculptField {
    Value,
    StepPos,
    Shape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliceSculptField {
    Start,
    End,
    RootMidi,
    LoopXfade,
    LoopMode,
}

/// Unified continuous/discrete sculpt target driven by `k/j`, `K/J`, `=`, and `Backspace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SculptTarget {
    Param(ParamTarget),
    Note {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
        field: NoteSculptField,
    },
    NoteLock {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
        target: ParamTarget,
    },
    CurvePoint {
        node: NodeId,
        index: usize,
        field: CurvePointSculptField,
    },
    Slice {
        node: NodeId,
        slice_index: Option<usize>,
        field: SliceSculptField,
    },
    SectionLoop(NodeId),
    SectionKeyRoot(NodeId),
    SectionScale(NodeId),
    SectionMeter(NodeId),
    SectionPin {
        section: NodeId,
        target: ParamTarget,
    },
    PolyVoices(GroupId),
    PolyLegato(GroupId),
    PolyGlide(GroupId),
    MasterLimiterCeiling(NodeId),
    SectionPartTranspose {
        section: NodeId,
        part: NodeId,
    },
    SectionPartPhase {
        section: NodeId,
        part: NodeId,
    },
    ProjectBpm,
    ProjectSwing,
}

impl SculptTarget {
    pub fn coalesce_key(self) -> CoalesceKey {
        match self {
            Self::Param(t) | Self::SectionPin { target: t, .. } => CoalesceKey::Param(t),
            Self::Note { node, step, .. } | Self::NoteLock { node, step, .. } => {
                CoalesceKey::Note { node, step }
            }
            Self::CurvePoint { node, .. } => CoalesceKey::CurvePoint(node),
            Self::Slice { node, .. } => CoalesceKey::SamplerRegion(node),
            Self::SectionLoop(node)
            | Self::SectionKeyRoot(node)
            | Self::SectionScale(node)
            | Self::SectionMeter(node)
            | Self::SectionPartTranspose { section: node, .. }
            | Self::SectionPartPhase { section: node, .. }
            | Self::MasterLimiterCeiling(node) => {
                CoalesceKey::Param(ParamTarget::node(node, ParamId(0)))
            }
            Self::PolyVoices(_) | Self::PolyLegato(_) | Self::PolyGlide(_) => {
                CoalesceKey::ProjectSwing
            }
            Self::ProjectBpm => CoalesceKey::ProjectBpm,
            Self::ProjectSwing => CoalesceKey::ProjectSwing,
        }
    }

    pub const fn as_param_target(self) -> Option<ParamTarget> {
        match self {
            Self::Param(t) => Some(t),
            _ => None,
        }
    }

    /// Format a normalized `[0.0, 1.0]` value for this [`SculptTarget`], rendering signed
    /// pluralized step offsets for [`Self::SectionPartPhase`] (`"0 steps"`, `"+2 steps"`,
    /// `"-1 step"`) while delegating standard scales to [`ValueScale::format`].
    pub fn format_value(self, scale: ValueScale, norm: f32) -> String {
        match self {
            Self::SectionPartPhase { .. } => {
                let steps = scale.denormalize(norm).round() as i32;
                let mag = crate::sheet::pluralize(steps.unsigned_abs() as usize, "step", "steps");
                if steps == 0 {
                    mag
                } else if steps > 0 {
                    format!("+{mag}")
                } else {
                    format!("-{mag}")
                }
            }
            _ => scale.format(norm),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SculptSubject {
    Node(NodeId),
    FoldedGroup(GroupId),
    Note {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    CurvePoint {
        node: NodeId,
        index: usize,
    },
    SamplerSlice {
        node: NodeId,
        slice_index: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum RadialEffect {
    CommitEndpoint(ClusterEndpoint),
    OpenSheet(SheetRequest),
    OpenConsoleStrip,
    OpenMacroStrip,
    ToggleJamHud,
    BindMacro {
        target: ParamTarget,
        macro_node: Option<NodeId>,
    },
    AttachModulator {
        target: ParamTarget,
        name: &'static str,
        body: NodeBody,
    },
    PlugHeldCordToParam {
        target: ParamTarget,
    },
    ArmMidiLearn {
        target: ParamTarget,
    },
    PinToGroupMacro {
        group: GroupId,
        node: NodeId,
        param: ParamId,
    },
    SpliceWire {
        wire: WireId,
        name: &'static str,
        body: NodeBody,
    },
    AttachNode {
        hub: NodeId,
        dir: CompassDir,
        name: &'static str,
        body: NodeBody,
    },
    ConnectHubSource {
        source: NodeId,
        hub: NodeId,
    },
    ConnectHubTarget {
        hub: NodeId,
        target: NodeId,
    },
    DisconnectWire(WireId),
    DissolveNode(NodeId),
    DeleteNode(NodeId),
    BeginRenameNode(NodeId),
    BeginRenameGroup(GroupId),
    PushSubRing(SubRingKind),
    SpawnStarterRig {
        hub: NodeId,
        rig: StarterRigKind,
    },
    SetScoreTransition {
        wire: WireId,
        transition: ScoreTransition,
    },
    ToggleArrangementRibbon,
    StarfieldZoomFit,
    StarfieldZoomOneToOne,
    ToggleSamplerZeroSnap,
    PinParamToMoon(ParamTarget),
    OpenNodeLens(NodeId),
    OpenSectionBasePicker(NodeId),
    SetSectionBase {
        section: NodeId,
        base_section: Option<NodeId>,
    },
    OpenSectionPins(NodeId),
    AddSectionPin {
        section: NodeId,
        target: ParamTarget,
    },
    ClearSectionPin {
        section: NodeId,
        target: ParamTarget,
    },
    OpenSectionMutes(NodeId),
    CycleSectionMuteOverride {
        section: NodeId,
        node: NodeId,
    },
    ClearSectionMutes(NodeId),
    OpenNoteLocks {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    AddNoteLock {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
        target: ParamTarget,
    },
    ClearNoteLocks {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    GroupToggleFold(GroupId),
    GroupWrap {
        scope: GroupScope,
        label: &'static str,
    },
    GroupToggleNeighborMember {
        group: GroupId,
        member: NodeId,
    },
    GroupPinActiveParam {
        group: GroupId,
        node: NodeId,
        param: ParamId,
    },
    GroupUnwrap(GroupId),
    CueSection {
        section: Option<NodeId>,
        pass: Option<u8>,
    },
    TransportTogglePlay,
    TransportToggleVamp,
    TransportToggleFollow,
    TransportToggleAudition,
    TransportToggleRecord,
    ToggleNodeMute(NodeId),
    ToggleNodeSolo(NodeId),
    ToggleWireMute(WireId),
    ToggleSendPrePost {
        bus: NodeId,
        wire: WireId,
    },
    CreateBusAuxSend {
        bus: NodeId,
        return_bus: Option<NodeId>,
    },
    ClearAudioClips,
    AuditionSpecificNode(NodeId),
    SampleProcessOp {
        node: NodeId,
        op: crate::action::SampleBufferOp,
    },
    PhraseApplyVoicing {
        node: NodeId,
        tick: u32,
        op: crate::lens::PhraseVoicingOp,
    },
    PhraseSplitTuplet {
        node: NodeId,
        tick: u32,
        divisor: u8,
    },
    PhraseTieMerge {
        node: NodeId,
        tick: u32,
    },
    PhraseClearNote {
        node: NodeId,
        tick: u32,
    },
    OrbitActivatePart {
        section: NodeId,
        part: NodeId,
    },
    OrbitSwapPart {
        section: NodeId,
        old_part: NodeId,
        new_part: NodeId,
    },
    OrbitRemovePart {
        section: NodeId,
        part: NodeId,
    },
    OrbitSpawnPart {
        section: NodeId,
        name: &'static str,
        body: NodeBody,
    },
    SplitAddZoneTarget {
        split: NodeId,
        target: NodeId,
    },
    SplitSpawnPadZone {
        split: NodeId,
        is_sampler: bool,
    },
    TonnetzFlip(cadence_core::music::NeoRiemannianOp),
    ClearMoonPins,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PetalRole {
    Action(RadialEffect),
    Sculpt {
        target: SculptTarget,
        scale: ValueScale,
        default_norm: f32,
        modulatable: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadialPetal {
    pub tag: PetalTag,
    pub label: String,
    pub role: PetalRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialKind {
    Flash {
        two_hop: bool,
    },
    Sculpt(SculptSubject),
    ParamBind {
        target: ParamTarget,
    },
    WireSculpt {
        wire: WireId,
    },
    HubWirePicker {
        hub: NodeId,
    },
    Splice {
        wire: WireId,
    },
    Attach {
        hub: NodeId,
        dir: CompassDir,
    },
    RenameNode {
        node: NodeId,
    },
    RenameGroup {
        group: GroupId,
    },
    SectionBasePicker {
        section: NodeId,
    },
    SectionPins {
        section: NodeId,
    },
    SectionMutes {
        section: NodeId,
    },
    NoteLocks {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    NodeOps {
        node: NodeId,
    },
    SubRing,
    GroupMenu,
    Go,
    Cue,
    Transport,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RadialStepOutcome {
    Consumed,
    Close,
    ExpandFlashTwoHop,
    OpenParamBind(ParamTarget),
    PinToMoon(ParamTarget),
    ExecuteAction(RadialEffect),
    SubmitRenameNode {
        node: NodeId,
        name: String,
    },
    SubmitRenameGroup {
        group: GroupId,
        name: String,
    },
    NudgeSculpt {
        target: SculptTarget,
        scale: ValueScale,
        steps: i32,
        coarse: bool,
    },
    ResetSculpt {
        target: SculptTarget,
        default_norm: f32,
    },
    ParseSculpt {
        target: SculptTarget,
        scale: ValueScale,
        text: String,
    },
}

/// Saved parent radial ring pushed when entering a composable sub-ring.
#[derive(Clone, Debug)]
pub struct RadialRingFrame {
    pub kind: RadialKind,
    pub title: String,
    pub petals: Vec<RadialPetal>,
    pub selected: usize,
}

/// Live interactive Radial Halo session with composable sub-ring stack and 2-char Flash prefixing.
#[derive(Clone, Debug)]
pub struct RadialSession {
    pub kind: RadialKind,
    pub title: String,
    pub anchor: crate::view::RadialAnchor,
    pub petals: Vec<RadialPetal>,
    pub selected: usize,
    pub value_input: Option<String>,
    pub subring_stack: Vec<RadialRingFrame>,
    pub flash_prefix: Option<char>,
    /// Optional 2-char lowercase Flash tags (`sa`, `sb`, …) keyed by petal index beyond `FLASH_SINGLE_CHAR_CAP`.
    pub flash_pairs: std::collections::BTreeMap<usize, (char, char)>,
}

impl RadialSession {
    pub fn new(
        kind: RadialKind,
        title: impl Into<String>,
        anchor: crate::view::RadialAnchor,
        petals: Vec<RadialPetal>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            anchor,
            petals,
            selected: 0,
            value_input: None,
            subring_stack: Vec::new(),
            flash_prefix: None,
            flash_pairs: std::collections::BTreeMap::new(),
        }
    }

    /// Canonical `"<Root> › <SubRing>"` breadcrumb title whenever `subring_stack` is non-empty.
    pub fn breadcrumb_title(&self) -> String {
        if self.subring_stack.is_empty() {
            return self.title.clone();
        }
        let mut parts: Vec<&str> = self
            .subring_stack
            .iter()
            .map(|f| f.title.as_str())
            .collect();
        parts.push(self.title.as_str());
        parts.join(" › ")
    }

    /// Canonical display badge for petal `index` (`"a"` for 1-char tags, `"sa"` for 2-char Flash tags).
    pub fn petal_badge(&self, index: usize) -> Option<String> {
        if let Some(&(a, b)) = self.flash_pairs.get(&index) {
            return Some(format!("{a}{b}"));
        }
        self.petals.get(index).map(|p| p.tag.as_char().to_string())
    }

    /// Push the current ring onto `subring_stack` and activate `child` while preserving `anchor`.
    pub fn push_subring(&mut self, child: Self) {
        let frame = RadialRingFrame {
            kind: self.kind,
            title: std::mem::replace(&mut self.title, child.title),
            petals: std::mem::replace(&mut self.petals, child.petals),
            selected: self.selected,
        };
        self.subring_stack.push(frame);
        self.kind = child.kind;
        self.selected = child.selected;
        self.value_input = child.value_input;
        self.flash_prefix = None;
    }

    /// Pop back to the previous parent ring if inside a composable sub-ring.
    pub fn pop_subring(&mut self) -> bool {
        let Some(parent) = self.subring_stack.pop() else {
            return false;
        };
        self.kind = parent.kind;
        self.title = parent.title;
        self.petals = parent.petals;
        self.selected = parent.selected.min(self.petals.len().saturating_sub(1));
        self.value_input = None;
        self.flash_prefix = None;
        true
    }

    /// Human-readable exact value / enum hint displayed whenever `=` exact value input is active.
    pub fn exact_input_hint(&self) -> Option<String> {
        self.value_input.as_ref()?;
        let PetalRole::Sculpt { scale, .. } = self.active_petal().map(|p| &p.role)? else {
            return None;
        };
        Some(match scale {
            ValueScale::Choice(labels) => format!("Options: {}", labels.join(" | ")),
            ValueScale::Bool => "Options: On | Off".to_string(),
            ValueScale::LogHz { min_hz, max_hz } => {
                format!("Hz ({min_hz:.0}..{max_hz:.0}Hz, e.g. 440Hz)")
            }
            ValueScale::DbFader => "dB (-inf..+6dB, e.g. -6dB)".to_string(),
            ValueScale::DbLinear { min_db, max_db, .. } => {
                format!("dB ({min_db:.0}..{max_db:+.0}dB)")
            }
            ValueScale::Semitones { min, max } => format!("Semitones ({min:+}..{max:+}st)"),
            ValueScale::Percent { bipolar: true } => "Percent (-100%..+100%)".to_string(),
            ValueScale::Percent { bipolar: false } => "Percent (0%..100%)".to_string(),
            ValueScale::Log { min, max, unit } | ValueScale::Linear { min, max, unit, .. } => {
                if unit.is_empty() {
                    format!("Range: {min}..{max}")
                } else {
                    format!("Range: {min}..{max} {unit}")
                }
            }
        })
    }

    #[inline]
    pub fn active_petal(&self) -> Option<&RadialPetal> {
        self.petals.get(self.selected)
    }

    #[inline]
    pub const fn is_value_entry_open(&self) -> bool {
        self.value_input.is_some()
    }

    /// True when the radial is operating in parameter-sculpting mode rather than pure action selection.
    #[inline]
    pub fn is_sculpt_mode(&self) -> bool {
        self.active_petal()
            .is_some_and(|p| matches!(p.role, PetalRole::Sculpt { .. }))
            || matches!(
                self.kind,
                RadialKind::Sculpt(_) | RadialKind::WireSculpt { .. }
            )
    }

    /// Synchronize pitch across all note-sculpt petals (and parent sub-ring frames) when `Octave`
    /// or `ChordVoicing` mutates `span.pitch`.
    pub fn update_note_pitch(&mut self, node: NodeId, step: u16, new_pitch: PitchSpec) {
        fn sync_kind(kind: &mut RadialKind, node: NodeId, step: u16, new_pitch: PitchSpec) {
            if let RadialKind::Sculpt(SculptSubject::Note {
                node: n,
                step: s,
                pitch,
            }) = kind
            {
                if *n == node && *s == step {
                    *pitch = new_pitch;
                }
            }
        }
        fn sync_petals(petals: &mut [RadialPetal], node: NodeId, step: u16, new_pitch: PitchSpec) {
            for petal in petals {
                match &mut petal.role {
                    PetalRole::Sculpt {
                        target:
                            SculptTarget::Note {
                                node: n,
                                step: s,
                                pitch,
                                ..
                            },
                        ..
                    } if *n == node && *s == step => {
                        *pitch = new_pitch;
                    }
                    PetalRole::Action(
                        RadialEffect::PushSubRing(
                            SubRingKind::PhraseArticulation {
                                node: n,
                                step: s,
                                pitch,
                            }
                            | SubRingKind::NotePitchChords {
                                node: n,
                                step: s,
                                pitch,
                            },
                        )
                        | RadialEffect::OpenNoteLocks {
                            node: n,
                            step: s,
                            pitch,
                        },
                    ) if *n == node && *s == step => {
                        *pitch = new_pitch;
                    }
                    _ => {}
                }
            }
        }
        sync_kind(&mut self.kind, node, step, new_pitch);
        sync_petals(&mut self.petals, node, step, new_pitch);
        for parent in &mut self.subring_stack {
            sync_kind(&mut parent.kind, node, step, new_pitch);
            sync_petals(&mut parent.petals, node, step, new_pitch);
        }
    }

    /// Synchronize breakpoint index across all curve-point petals when `StepPos` re-sorts `points`.
    pub fn update_curve_point_index(&mut self, node: NodeId, new_index: usize) {
        if let RadialKind::Sculpt(SculptSubject::CurvePoint { node: n, index }) = &mut self.kind {
            if *n == node {
                *index = new_index;
                self.title = format!("Curve Point #{}", new_index + 1);
            }
        }
        for petal in &mut self.petals {
            if let PetalRole::Sculpt {
                target: SculptTarget::CurvePoint { node: n, index, .. },
                ..
            } = &mut petal.role
            {
                if *n == node {
                    *index = new_index;
                }
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> RadialStepOutcome {
        if let Some(buf) = &mut self.value_input {
            return match key.code {
                KeyCode::Esc => {
                    self.value_input = None;
                    if matches!(
                        self.kind,
                        RadialKind::RenameNode { .. } | RadialKind::RenameGroup { .. }
                    ) {
                        RadialStepOutcome::Close
                    } else {
                        RadialStepOutcome::Consumed
                    }
                }
                KeyCode::Backspace => {
                    buf.pop();
                    RadialStepOutcome::Consumed
                }
                KeyCode::Enter => {
                    let submitted = self.value_input.take().unwrap_or_default();
                    match self.kind {
                        RadialKind::RenameNode { node } => {
                            return RadialStepOutcome::SubmitRenameNode {
                                node,
                                name: submitted,
                            };
                        }
                        RadialKind::RenameGroup { group } => {
                            return RadialStepOutcome::SubmitRenameGroup {
                                group,
                                name: submitted,
                            };
                        }
                        _ => {}
                    }
                    if let Some(RadialPetal {
                        role: PetalRole::Sculpt { target, scale, .. },
                        ..
                    }) = self.active_petal()
                    {
                        RadialStepOutcome::ParseSculpt {
                            target: *target,
                            scale: *scale,
                            text: submitted,
                        }
                    } else {
                        RadialStepOutcome::Consumed
                    }
                }
                KeyCode::Char(ch)
                    if !ch.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    buf.push(ch);
                    RadialStepOutcome::Consumed
                }
                _ => RadialStepOutcome::Consumed,
            };
        }

        if key.code == KeyCode::Esc {
            if self.flash_prefix.take().is_some() {
                return RadialStepOutcome::Consumed;
            }
            if self.pop_subring() {
                return RadialStepOutcome::Consumed;
            }
            return RadialStepOutcome::Close;
        }
        if self.petals.is_empty() {
            return RadialStepOutcome::Close;
        }

        if let RadialKind::Flash { two_hop } = self.kind {
            let lower = match key.code {
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    Some(c.to_ascii_lowercase())
                }
                _ => None,
            };
            if self.flash_prefix.is_none() && !two_hop && lower == Some('f') {
                return RadialStepOutcome::ExpandFlashTwoHop;
            }
            if let Some(prefix) = self.flash_prefix {
                if key.code == KeyCode::Backspace {
                    self.flash_prefix = None;
                    return RadialStepOutcome::Consumed;
                }
                if let Some(ch) = lower {
                    self.flash_prefix = None;
                    if let Some((&idx, _)) = self
                        .flash_pairs
                        .iter()
                        .find(|&(_, &(a, b))| a == prefix && b == ch)
                    {
                        if let Some(petal) = self.petals.get(idx) {
                            self.selected = idx;
                            return match &petal.role {
                                PetalRole::Action(eff) => {
                                    RadialStepOutcome::ExecuteAction(eff.clone())
                                }
                                PetalRole::Sculpt { .. } => RadialStepOutcome::Consumed,
                            };
                        }
                    }
                    return RadialStepOutcome::Consumed;
                }
            } else if let Some(ch) = lower {
                if self.flash_pairs.values().any(|&(first, _)| first == ch) {
                    self.flash_prefix = Some(ch);
                    return RadialStepOutcome::Consumed;
                }
                if let Some(idx) = self.petals.iter().enumerate().position(|(i, p)| {
                    !self.flash_pairs.contains_key(&i)
                        && matches!(p.tag, PetalTag::Safe(t) if t.as_char() == ch)
                }) {
                    self.selected = idx;
                    return match &self.petals[idx].role {
                        PetalRole::Action(eff) => RadialStepOutcome::ExecuteAction(eff.clone()),
                        PetalRole::Sculpt { .. } => RadialStepOutcome::Consumed,
                    };
                }
            }
        }

        if self.kind == RadialKind::Go {
            if let Some(ch) = key.plain_char() {
                match ch {
                    '0' => {
                        return RadialStepOutcome::ExecuteAction(RadialEffect::StarfieldZoomFit);
                    }
                    '1' => {
                        return RadialStepOutcome::ExecuteAction(
                            RadialEffect::StarfieldZoomOneToOne,
                        );
                    }
                    'b' => {
                        return RadialStepOutcome::ExecuteAction(RadialEffect::OpenConsoleStrip);
                    }
                    'p' => {
                        return RadialStepOutcome::ExecuteAction(RadialEffect::ToggleJamHud);
                    }
                    'P' => {
                        return RadialStepOutcome::ExecuteAction(RadialEffect::OpenSheet(
                            SheetRequest::SongProperties,
                        ));
                    }
                    _ => {}
                }
            }
        }

        let len = self.petals.len();
        match (key.code, key.modifiers.contains(KeyModifiers::SHIFT)) {
            (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
                self.selected = (self.selected + len - 1) % len;
                return RadialStepOutcome::Consumed;
            }
            (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
                self.selected = (self.selected + 1) % len;
                return RadialStepOutcome::Consumed;
            }
            _ => {}
        }

        let nudge = match (key.code, key.modifiers.contains(KeyModifiers::SHIFT)) {
            (KeyCode::Char('k'), _) | (KeyCode::Up, false) => Some((1, false)),
            (KeyCode::Char('j'), _) | (KeyCode::Down, false) => Some((-1, false)),
            (KeyCode::Char('K'), _) | (KeyCode::Up, true) => Some((1, true)),
            (KeyCode::Char('J'), _) | (KeyCode::Down, true) => Some((-1, true)),
            _ => None,
        };
        if let Some((steps, coarse)) = nudge {
            if let Some(RadialPetal {
                role: PetalRole::Sculpt { target, scale, .. },
                ..
            }) = self.active_petal()
            {
                return RadialStepOutcome::NudgeSculpt {
                    target: *target,
                    scale: *scale,
                    steps,
                    coarse,
                };
            }
            return RadialStepOutcome::Consumed;
        }

        if key.code == KeyCode::Backspace {
            if let Some(RadialPetal {
                role:
                    PetalRole::Sculpt {
                        target,
                        default_norm,
                        ..
                    },
                ..
            }) = self.active_petal()
            {
                return RadialStepOutcome::ResetSculpt {
                    target: *target,
                    default_norm: *default_norm,
                };
            }
            return RadialStepOutcome::Consumed;
        }

        if key.plain_char() == Some('=') {
            if matches!(
                self.active_petal().map(|p| &p.role),
                Some(PetalRole::Sculpt { .. })
            ) {
                self.value_input = Some(String::new());
            }
            return RadialStepOutcome::Consumed;
        }

        if key.plain_char() == Some('W') {
            if let Some(RadialPetal {
                role:
                    PetalRole::Sculpt {
                        target: SculptTarget::Param(param_target),
                        modulatable: true,
                        ..
                    },
                ..
            }) = self.active_petal()
            {
                return RadialStepOutcome::OpenParamBind(*param_target);
            }
            return RadialStepOutcome::Consumed;
        }

        if key.code == KeyCode::Enter {
            return match self.active_petal().map(|p| &p.role) {
                Some(PetalRole::Action(eff)) => RadialStepOutcome::ExecuteAction(eff.clone()),
                Some(PetalRole::Sculpt { .. }) => {
                    self.value_input = Some(String::new());
                    RadialStepOutcome::Consumed
                }
                None => RadialStepOutcome::Close,
            };
        }

        if key.plain_char() == Some('z')
            && !matches!(self.kind, RadialKind::GroupMenu | RadialKind::Flash { .. })
            && !self
                .petals
                .iter()
                .any(|p| p.tag == PetalTag::Safe(SafeTag::Z))
        {
            if let Some(RadialPetal {
                role:
                    PetalRole::Sculpt {
                        target: SculptTarget::Param(param_target),
                        ..
                    },
                ..
            }) = self.active_petal()
            {
                return RadialStepOutcome::PinToMoon(*param_target);
            }
            if let RadialKind::Sculpt(SculptSubject::Node(nid)) = self.kind {
                return RadialStepOutcome::PinToMoon(ParamTarget::node(nid, ParamId(0)));
            }
        }

        if let Some(tag) = key.plain_char().and_then(PetalTag::from_key_char) {
            if let Some(idx) = self.petals.iter().position(|p| p.tag == tag) {
                self.selected = idx;
                return match &self.petals[idx].role {
                    PetalRole::Action(eff) => RadialStepOutcome::ExecuteAction(eff.clone()),
                    PetalRole::Sculpt { .. } => RadialStepOutcome::Consumed,
                };
            }
        }
        RadialStepOutcome::Consumed
    }
}

/// Cap any radial petal list at `MAX_RADIAL_PETALS` (8), folding overflow into composable `More >` sub-rings.
pub fn cap_petals_with_overflow(
    overflow_title: impl Into<String>,
    mut petals: Vec<RadialPetal>,
) -> Vec<RadialPetal> {
    if petals.len() <= MAX_RADIAL_PETALS {
        return petals;
    }
    let title = overflow_title.into();
    let keep = MAX_RADIAL_PETALS.saturating_sub(1);
    let rest = petals.split_off(keep);
    let capped_rest = cap_petals_with_overflow(format!("{title} (More)"), rest);
    let mut alloc = cadence_core::graph::SafeTagAllocator::new();
    for p in &petals {
        if let PetalTag::Safe(t) = p.tag {
            alloc.reserve(t);
        }
    }
    let overflow_tag = alloc
        .allocate_preferred(Some(SafeTag::M), "More")
        .unwrap_or(SafeTag::Q);
    petals.push(RadialPetal {
        tag: PetalTag::Safe(overflow_tag),
        label: "More >".into(),
        role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::MorePetals {
            title,
            petals: capped_rest,
        })),
    });
    petals
}

pub fn read_sculpt_norm(project: &Project, target: SculptTarget, scale: ValueScale) -> Result<f32> {
    let norm = match target {
        SculptTarget::Param(ParamTarget::Node { node, param }) => {
            if let Some(n) = project.graph.node(node) {
                if let NodeBody::Section(sec) = &n.body {
                    if let Ok(resolved) = project.resolve_section(node) {
                        sec.read_resolved_param_norm(param, &resolved)
                            .unwrap_or(0.0)
                    } else {
                        n.body.read_param_norm(param).unwrap_or(0.0)
                    }
                } else {
                    n.body.read_param_norm(param).unwrap_or(0.0)
                }
            } else {
                0.0
            }
        }
        SculptTarget::Param(ParamTarget::Wire { wire, param }) => project
            .graph
            .wire(wire)
            .and_then(|w| w.read_param_norm(param))
            .unwrap_or(0.0),
        SculptTarget::Note {
            node,
            step,
            pitch,
            field,
        } => leaf_menus::read_note_sculpt_norm(project, node, step, pitch, field, scale),
        SculptTarget::NoteLock {
            node,
            step,
            pitch,
            target: lock_target,
        } => project
            .graph
            .node(node)
            .and_then(|n| match &n.body {
                NodeBody::Notes(ns) => ns
                    .events
                    .iter()
                    .find(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
                    .or_else(|| ns.events.iter().find(|ev| ev.step_index() == step))
                    .and_then(|ev| {
                        ev.locks
                            .iter()
                            .find_map(|&(t, v)| (t == lock_target).then_some(v))
                    }),
                _ => None,
            })
            .unwrap_or(0.0),
        SculptTarget::CurvePoint { node, index, field } => {
            leaf_menus::read_curve_point_sculpt_norm(project, node, index, field, scale)
        }
        SculptTarget::Slice {
            node,
            slice_index,
            field,
        } => leaf_menus::read_slice_sculpt_norm(project, node, slice_index, field, scale),
        SculptTarget::SectionLoop(section) => {
            let idx = project
                .graph
                .wires()
                .values()
                .find_map(|w| {
                    if !w.muted
                        && w.from == (section, OutPort::Out)
                        && w.to == (section, InPort::ScoreIn)
                    {
                        if let WirePayload::Score(ScoreEdge {
                            transition: ScoreTransition::LoopBack { repeats },
                            ..
                        }) = w.payload
                        {
                            return Some(usize::from(repeats).clamp(1, 15));
                        }
                    }
                    None
                })
                .unwrap_or(0);
            scale.normalize(idx as f32)
        }
        SculptTarget::SectionKeyRoot(section) => {
            let pc = project
                .resolve_section(section)
                .map_or(project.meta.scale.root_midi % 12, |r| {
                    r.scale.root_midi % 12
                });
            scale.normalize(f32::from(pc))
        }
        SculptTarget::SectionScale(section) => {
            let sc = project
                .resolve_section(section)
                .map_or_else(|_| project.meta.scale.clone(), |r| r.scale);
            let idx = cadence_core::music::NAMED_SCALES
                .iter()
                .position(|ns| ns.intervals == sc.intervals.as_slice())
                .unwrap_or(0);
            scale.normalize(idx as f32)
        }
        SculptTarget::SectionMeter(section) => {
            let ts = project
                .resolve_section(section)
                .map_or(project.meta.time_signature, |r| r.time_signature);
            let idx = menus::METER_PRESETS
                .iter()
                .position(|&m| m == ts)
                .unwrap_or(2);
            scale.normalize(idx as f32)
        }
        SculptTarget::SectionPin {
            section,
            target: pin_target,
        } => project
            .graph
            .node(section)
            .and_then(|n| match &n.body {
                NodeBody::Section(sec) => sec.deltas.iter().rev().find_map(|d| match *d {
                    SectionDelta::Pin { target: t, norm } if t == pin_target => Some(norm),
                    _ => None,
                }),
                _ => None,
            })
            .or_else(|| {
                project
                    .resolve_section(section)
                    .ok()
                    .and_then(|r| r.pins.get(&pin_target).copied())
            })
            .unwrap_or(0.0),
        SculptTarget::PolyVoices(gid) => {
            let voices = match project.graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { voices, .. }) => f32::from((*voices).clamp(1, 16)),
                _ => 8.0,
            };
            scale.normalize(voices)
        }
        SculptTarget::PolyLegato(gid) => {
            let leg = match project.graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { legato, .. }) => f32::from(u8::from(*legato)),
                _ => 0.0,
            };
            scale.normalize(leg)
        }
        SculptTarget::PolyGlide(gid) => {
            let glide = match project.graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { glide_ms, .. }) => *glide_ms,
                _ => 0.0,
            };
            scale.normalize(glide)
        }
        SculptTarget::MasterLimiterCeiling(master_id) => {
            let lim_norm = crate::lens::collect_bus_inline_insert_ids(
                project,
                master_id,
                cadence_core::graph::BusRole::Master,
            )
            .into_iter()
            .find_map(|ins_id| {
                let n = project.graph.node(ins_id)?;
                matches!(n.body, NodeBody::Limiter(_))
                    .then(|| n.body.read_param_norm(ParamId(0)))
                    .flatten()
            })
            .unwrap_or(17.7 / 17.9);
            lim_norm
        }
        SculptTarget::SectionPartTranspose { section, part } => {
            let semi = project
                .resolve_section_orchestration(section)
                .ok()
                .and_then(|r| r.transposes.get(&part).copied())
                .unwrap_or(0);
            scale.normalize(f32::from(semi))
        }
        SculptTarget::SectionPartPhase { section, part } => {
            let ph = project
                .resolve_section_orchestration(section)
                .ok()
                .and_then(|r| r.phase_offsets.get(&part).copied())
                .unwrap_or(0);
            scale.normalize(f32::from(ph))
        }
        SculptTarget::ProjectBpm => scale.normalize(project.meta.bpm as f32),
        SculptTarget::ProjectSwing => scale.normalize(project.meta.swing),
    };
    Ok(norm.clamp(0.0, 1.0))
}
