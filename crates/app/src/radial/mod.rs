//! `{h, j, k, l}`-free Radial-Chord engine (`RadialSession`, `PetalTag`, `SculptTarget`,
//! and `RadialStepOutcome`).

pub mod global_menus;
pub mod leaf_menus;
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

/// `{h, j, k, l}`-free radial petal tag (`SafeTag` plus explicit `,` punctuation in `g`).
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
        match self {
            Self::Safe(t) => t.as_char().to_string(),
            Self::Comma => ",".into(),
        }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetRequest {
    Settings,
    Devices,
    SampleBrowser { target_sampler: Option<NodeId> },
    PresetBrowser,
    FileHub,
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
            | Self::SectionMeter(node) => CoalesceKey::Param(ParamTarget::node(node, ParamId(0))),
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
    DeleteNode(NodeId),
    BeginRenameNode(NodeId),
    BeginRenameGroup(GroupId),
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

/// Live interactive Radial Halo session.
#[derive(Clone, Debug)]
pub struct RadialSession {
    pub kind: RadialKind,
    pub title: String,
    pub anchor: crate::view::RadialAnchor,
    pub petals: Vec<RadialPetal>,
    pub selected: usize,
    pub value_input: Option<String>,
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
        }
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

    /// Synchronize pitch across all note-sculpt petals when `Octave` or `ChordVoicing` mutates `span.pitch`.
    pub fn update_note_pitch(&mut self, node: NodeId, step: u16, new_pitch: PitchSpec) {
        if let RadialKind::Sculpt(SculptSubject::Note {
            node: n,
            step: s,
            pitch,
        }) = &mut self.kind
        {
            if *n == node && *s == step {
                *pitch = new_pitch;
            }
        }
        for petal in &mut self.petals {
            if let PetalRole::Sculpt {
                target:
                    SculptTarget::Note {
                        node: n,
                        step: s,
                        pitch,
                        ..
                    },
                ..
            } = &mut petal.role
            {
                if *n == node && *s == step {
                    *pitch = new_pitch;
                }
            }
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

        if key.code == KeyCode::Esc || self.petals.is_empty() {
            return RadialStepOutcome::Close;
        }
        if self.kind == (RadialKind::Flash { two_hop: false }) && key.plain_char() == Some('f') {
            return RadialStepOutcome::ExpandFlashTwoHop;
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
        SculptTarget::ProjectBpm => scale.normalize(project.meta.bpm as f32),
        SculptTarget::ProjectSwing => scale.normalize(project.meta.swing),
    };
    Ok(norm.clamp(0.0, 1.0))
}
