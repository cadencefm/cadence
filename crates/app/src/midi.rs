//! Session MIDI controller engine composing `cadence_core::midi_map` directly:
//! MIDI Learn (`e -> <tag> -> W -> i`), hardware `MidiProfile`s, soft-pickup takeover,
//! `MidiPadMode` performance pads, live event monitor, and bi-directional `MidiFeedback`.

pub use cadence_core::midi_map::{
    FeedbackProtocol, MidiFeedback, MidiMapping, MidiPadMode, MidiProfile, MidiSource, MidiTarget,
    MidiTransportAction, MidiValueMode, TransportLedKind, MAX_MIDI_PROFILE_BYTES,
};

use crate::cluster::ClusterSolver;
use crate::host_io::HostIo;
use crate::leaf::LeafController;
use crate::score_walk::ScoreTimeline;
use cadence_core::config::UserConfig;
use cadence_core::graph::{
    BusRole, ClusterEndpoint, MacroSpec, NodeBody, NodeId, ParamId, ParamTarget, Project,
};
use cadence_core::music::note_name;
use cadence_core::runtime::MidiMessage;
use std::collections::{HashMap, VecDeque};

const MAX_MIDI_MONITOR_EVENTS: usize = 32;
const PICKUP_TOLERANCE: f32 = 0.04;

/// Graph & controller context supplied when routing an incoming [`MidiMessage`].
#[derive(Clone, Copy, Debug)]
pub struct MidiDispatchCtx<'a> {
    pub project: &'a Project,
    pub focus: ClusterEndpoint,
    pub center_id: NodeId,
    pub pickup_enabled: bool,
    pub pad_mode: MidiPadMode,
}

/// Resolved effect produced by an incoming [`MidiMessage`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResolvedMidiEvent {
    SetParamNorm {
        target: ParamTarget,
        norm: f32,
    },
    NudgeParam {
        target: ParamTarget,
        delta: i32,
    },
    SetNodeMute {
        node: NodeId,
        muted: Option<bool>,
    },
    SetNodeSolo {
        node: NodeId,
        solo: Option<bool>,
    },
    Transport(MidiTransportAction),
    LiveNoteOn {
        channel: u8,
        note: u8,
        velocity: f32,
    },
    LiveNoteOff {
        channel: u8,
        note: u8,
    },
}

/// Session MIDI Learn state, active [`MidiProfile`], user [`MidiMapping`]s,
/// soft-pickup takeover latches, and bi-directional [`MidiFeedback`] diffing.
#[derive(Clone, Debug)]
pub struct MidiState {
    pub learning: Option<MidiTarget>,
    pub encoder_mode: MidiValueMode,
    pub profile: MidiProfile,
    pub bindings: Vec<MidiMapping>,
    pub monitor_log: VecDeque<String>,
    next_id: u64,
    last_cc_norm: HashMap<(u8, u8), f32>,
    latched_cc: HashMap<(u8, u8), ParamTarget>,
    daw_mode_initialized: bool,
    last_feedback: Vec<MidiFeedback>,
}

impl Default for MidiState {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiState {
    pub fn new() -> Self {
        Self {
            learning: None,
            encoder_mode: MidiValueMode::Absolute,
            profile: MidiProfile::generic(),
            bindings: Vec::new(),
            monitor_log: VecDeque::with_capacity(MAX_MIDI_MONITOR_EVENTS),
            next_id: 1,
            last_cc_norm: HashMap::new(),
            latched_cc: HashMap::new(),
            daw_mode_initialized: false,
            last_feedback: Vec::new(),
        }
    }

    /// Initialize [`MidiState`] from `config` (loading custom `midi_profile_path` via `io` when set).
    pub fn from_config(config: &UserConfig, io: &dyn HostIo) -> Self {
        let profile = config
            .midi_profile_path
            .as_deref()
            .and_then(|p| io.read_bounded(p, MAX_MIDI_PROFILE_BYTES).ok())
            .and_then(|bytes| MidiProfile::from_json_bytes(&bytes).ok())
            .unwrap_or_else(|| MidiProfile::by_id(&config.midi_profile));
        let bindings = config.midi_mappings.clone();
        let next_id = bindings
            .iter()
            .map(|b| b.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1);
        Self {
            learning: None,
            encoder_mode: MidiValueMode::Absolute,
            profile,
            bindings,
            monitor_log: VecDeque::with_capacity(MAX_MIDI_MONITOR_EVENTS),
            next_id,
            last_cc_norm: HashMap::new(),
            latched_cc: HashMap::new(),
            daw_mode_initialized: false,
            last_feedback: Vec::new(),
        }
    }

    /// Install a new active hardware [`MidiProfile`], resetting DAW-mode handshake and pickup latches.
    pub fn set_profile(&mut self, profile: MidiProfile) {
        self.profile = profile;
        self.daw_mode_initialized = false;
        self.last_feedback.clear();
        self.latched_cc.clear();
    }

    #[inline]
    pub fn arm_learn(&mut self, target: Option<MidiTarget>) {
        self.learning = target;
    }

    pub fn bind(&mut self, source: MidiSource, mode: MidiValueMode, target: MidiTarget) -> u64 {
        self.bind_labeled(source, mode, target, None)
    }

    pub fn bind_labeled(
        &mut self,
        source: MidiSource,
        mode: MidiValueMode,
        target: MidiTarget,
        custom_label: Option<String>,
    ) -> u64 {
        self.bindings
            .retain(|b| !(b.source == source && b.target == target));
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        let mut mapping = MidiMapping::new(id, source, mode, target);
        if let Some(lbl) = custom_label {
            let trimmed: String = lbl.chars().filter(|c| !c.is_control()).take(80).collect();
            if !trimmed.is_empty() {
                mapping.label = trimmed;
            }
        }
        self.bindings.push(mapping);
        id
    }

    pub fn unbind(&mut self, id: u64) -> bool {
        let before = self.bindings.len();
        self.bindings.retain(|b| b.id != id);
        self.bindings.len() != before
    }

    /// Prune user bindings (and armed MIDI Learn state) referencing deleted graph nodes or wires.
    pub fn prune_deleted_targets(&mut self, project: &Project) -> bool {
        let valid = |target: MidiTarget| -> bool {
            match target {
                MidiTarget::Param {
                    target: ParamTarget::Node { node, .. },
                }
                | MidiTarget::NodeMute { node }
                | MidiTarget::NodeSolo { node } => project.graph.node(node).is_some(),
                MidiTarget::Param {
                    target: ParamTarget::Wire { wire, .. },
                } => project.graph.wire(wire).is_some(),
                MidiTarget::FocusedMacro { .. }
                | MidiTarget::BusGain { .. }
                | MidiTarget::MasterGain
                | MidiTarget::Transport { .. } => true,
            }
        };
        if self.learning.is_some_and(|t| !valid(t)) {
            self.learning = None;
        }
        let before = self.bindings.len();
        self.bindings.retain(|b| valid(b.target));
        self.latched_cc.retain(|_, pt| match *pt {
            ParamTarget::Node { node, .. } => project.graph.node(node).is_some(),
            ParamTarget::Wire { wire, .. } => project.graph.wire(wire).is_some(),
        });
        self.bindings.len() != before
    }

    pub fn bindings_for_param(&self, target: ParamTarget) -> impl Iterator<Item = &MidiMapping> {
        self.bindings
            .iter()
            .filter(move |b| b.target == MidiTarget::Param { target })
    }

    /// Format a human-readable label for `target` using live node and parameter names in `project`.
    pub fn target_label(&self, project: &Project, target: MidiTarget) -> String {
        match target {
            MidiTarget::Param {
                target: ParamTarget::Node { node, param },
            } => {
                if let Some(n) = project.graph.node(node) {
                    let pname = n
                        .body
                        .param_spec(param)
                        .map_or_else(|| format!("p{param}"), |s| s.name.to_string());
                    return format!("{} · {pname}", n.name);
                }
                target.default_label()
            }
            MidiTarget::Param {
                target: ParamTarget::Wire { wire, param },
            } => {
                if let Some(w) = project.graph.wire(wire) {
                    if let Some(spec) = w.param_spec(param) {
                        return format!("Wire #{wire} · {}", spec.name);
                    }
                }
                target.default_label()
            }
            MidiTarget::NodeMute { node } => project
                .graph
                .node(node)
                .map_or_else(|| target.default_label(), |n| format!("Mute {}", n.name)),
            MidiTarget::NodeSolo { node } => project
                .graph
                .node(node)
                .map_or_else(|| target.default_label(), |n| format!("Solo {}", n.name)),
            _ => target.default_label(),
        }
    }

    /// Combined table of user-learned bindings and unshadowed profile mappings for UI inspection.
    pub fn display_bindings(&self, project: &Project) -> Vec<(u64, String, String)> {
        let mut out: Vec<(u64, String, String)> = self
            .bindings
            .iter()
            .map(|b| {
                (
                    b.id,
                    b.source.display_label(),
                    self.target_label(project, b.target),
                )
            })
            .collect();
        let next_display_base = out
            .iter()
            .map(|(id, _, _)| *id)
            .max()
            .unwrap_or(0)
            .max(10_000);
        for (idx, pm) in self.profile.mappings.iter().enumerate() {
            let shadowed = self.bindings.iter().any(|ub| ub.source == pm.source);
            if !shadowed {
                out.push((
                    next_display_base + (idx as u64) + 1,
                    pm.source.display_label(),
                    self.target_label(project, pm.target),
                ));
            }
        }
        out
    }

    /// Merge user `bindings` on top of `profile` into a self-contained, validated [`MidiProfile`].
    pub fn export_merged_profile(&self) -> MidiProfile {
        let mut merged = Vec::new();
        let mut id = 1u64;
        for b in &self.bindings {
            let mut copy = b.clone();
            copy.id = id;
            id += 1;
            merged.push(copy);
        }
        for pm in &self.profile.mappings {
            if !self.bindings.iter().any(|ub| ub.source == pm.source) {
                let mut copy = pm.clone();
                copy.id = id;
                id += 1;
                merged.push(copy);
            }
        }
        MidiProfile {
            id: self.profile.id.clone(),
            name: self.profile.name.clone(),
            feedback: self.profile.feedback,
            pad_channel: self.profile.pad_channel,
            pad_notes: self.profile.pad_notes,
            mappings: merged,
        }
    }

    /// Resolve a continuous/discrete [`MidiTarget`] to its concrete [`ParamTarget`] in `project`.
    pub fn resolve_param_target(
        project: &Project,
        focus: ClusterEndpoint,
        center_id: NodeId,
        target: MidiTarget,
    ) -> Option<ParamTarget> {
        match target {
            MidiTarget::Param { target } => Some(target),
            MidiTarget::FocusedMacro { slot } => {
                let idx = usize::from(slot);
                if let ClusterEndpoint::FoldedGroup(gid) = focus {
                    let group = project.graph.group(gid)?;
                    if let Some(&(_, _, mnid, pid)) = group.macro_pins.get(idx) {
                        return Some(ParamTarget::node(mnid, pid));
                    }
                    let primary = ClusterSolver::primary_group_member(&project.graph, gid)?;
                    let spec = project.graph.node(primary)?.body.param_specs().get(idx)?;
                    return Some(ParamTarget::node(primary, spec.id));
                }
                let nid = focus.as_node().unwrap_or(center_id);
                if let Some(spec) = project
                    .graph
                    .node(nid)
                    .and_then(|n| n.body.param_specs().get(idx))
                {
                    return Some(ParamTarget::node(nid, spec.id));
                }
                let macro_nid = project
                    .graph
                    .nodes()
                    .iter()
                    .filter_map(|(&id, n)| matches!(n.body, NodeBody::Macro(_)).then_some(id))
                    .nth(idx)?;
                Some(ParamTarget::node(macro_nid, MacroSpec::PARAM_VALUE))
            }
            MidiTarget::BusGain { slot } => {
                let non_master: Vec<NodeId> = LeafController::ordered_buses(project)
                    .into_iter()
                    .filter(|&bid| {
                        !matches!(
                            project.graph.node(bid).map(|n| &n.body),
                            Some(NodeBody::Bus(b)) if b.role == BusRole::Master
                        )
                    })
                    .collect();
                let bus_id = *non_master.get(usize::from(slot))?;
                Some(ParamTarget::node(bus_id, ParamId(0)))
            }
            MidiTarget::MasterGain => {
                let master_id = project.graph.master_bus_id()?;
                Some(ParamTarget::node(master_id, ParamId(0)))
            }
            MidiTarget::NodeMute { .. }
            | MidiTarget::NodeSolo { .. }
            | MidiTarget::Transport { .. } => None,
        }
    }

    pub fn record_monitor(&mut self, msg: MidiMessage) {
        let line = match msg {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => format!(
                "CH{:02} NoteOn  {} ({note}) vel={velocity}",
                channel + 1,
                note_name(note)
            ),
            MidiMessage::NoteOff { channel, note } => {
                format!("CH{:02} NoteOff {} ({note})", channel + 1, note_name(note))
            }
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => format!("CH{:02} CC {:03}  val={value:3}", channel + 1, controller),
            MidiMessage::PitchBend { channel, value } => {
                format!("CH{:02} Bend    {value:+}", channel + 1)
            }
            MidiMessage::ProgramChange { channel, program } => {
                format!("CH{:02} Prog    {program}", channel + 1)
            }
            MidiMessage::Mmc { command } => format!("MMC cmd=0x{command:02X}"),
        };
        if self.monitor_log.len() >= MAX_MIDI_MONITOR_EVENTS {
            self.monitor_log.pop_front();
        }
        self.monitor_log.push_back(line);
    }

    /// Process an incoming [`MidiMessage`] in `ctx`, returning `(resolved_events, bindings_changed)`.
    pub fn process_message_in_ctx(
        &mut self,
        msg: MidiMessage,
        ctx: &MidiDispatchCtx<'_>,
    ) -> (Vec<ResolvedMidiEvent>, bool) {
        self.record_monitor(msg);
        let mut learned_changed = false;

        if let Some(learn_target) = self.learning {
            let is_param = matches!(
                learn_target,
                MidiTarget::Param { .. }
                    | MidiTarget::FocusedMacro { .. }
                    | MidiTarget::BusGain { .. }
                    | MidiTarget::MasterGain
            );
            let learned_source = match msg {
                MidiMessage::Control {
                    channel,
                    controller,
                    ..
                } => {
                    let mode = if is_param {
                        self.encoder_mode
                    } else if matches!(learn_target, MidiTarget::Transport { .. }) {
                        MidiValueMode::Trigger
                    } else {
                        MidiValueMode::Toggle
                    };
                    Some((
                        MidiSource::Cc {
                            channel: Some(channel),
                            cc: controller,
                        },
                        mode,
                        Some((channel, controller)),
                    ))
                }
                MidiMessage::NoteOn { channel, note, .. } => {
                    let mode = if is_param {
                        MidiValueMode::Absolute
                    } else if matches!(learn_target, MidiTarget::Transport { .. }) {
                        MidiValueMode::Trigger
                    } else {
                        MidiValueMode::Toggle
                    };
                    Some((
                        MidiSource::Note {
                            channel: Some(channel),
                            note,
                        },
                        mode,
                        None,
                    ))
                }
                MidiMessage::PitchBend { channel, .. } if is_param => Some((
                    MidiSource::PitchBend {
                        channel: Some(channel),
                    },
                    MidiValueMode::Absolute,
                    None,
                )),
                _ => None,
            };
            if let Some((src, mode, cc_key)) = learned_source {
                self.learning = None;
                let lbl = self.target_label(ctx.project, learn_target);
                self.bind_labeled(src, mode, learn_target, Some(lbl));
                if let (Some(key), Some(pt)) = (
                    cc_key,
                    Self::resolve_param_target(ctx.project, ctx.focus, ctx.center_id, learn_target),
                ) {
                    self.latched_cc.insert(key, pt);
                }
                learned_changed = true;
            }
        }

        let mut events = Vec::new();
        match msg {
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => {
                let user_matched: Vec<MidiMapping> = self
                    .bindings
                    .iter()
                    .filter(|b| b.source.matches_cc(channel, controller))
                    .cloned()
                    .collect();
                let active: Vec<MidiMapping> = if !user_matched.is_empty() {
                    user_matched
                } else {
                    self.profile
                        .mappings
                        .iter()
                        .filter(|b| b.source.matches_cc(channel, controller))
                        .cloned()
                        .collect()
                };

                for m in &active {
                    self.apply_cc_mapping(m, channel, controller, value, ctx, &mut events);
                }
            }
            MidiMessage::PitchBend { channel, value } => {
                let user_matched: Vec<MidiMapping> = self
                    .bindings
                    .iter()
                    .filter(|b| b.source.matches_pitch_bend(channel))
                    .cloned()
                    .collect();
                let active: Vec<MidiMapping> = if !user_matched.is_empty() {
                    user_matched
                } else {
                    self.profile
                        .mappings
                        .iter()
                        .filter(|b| b.source.matches_pitch_bend(channel))
                        .cloned()
                        .collect()
                };
                let raw_norm = ((f32::from(value) + 8192.0) / 16383.0).clamp(0.0, 1.0);
                for m in &active {
                    if let Some(pt) =
                        Self::resolve_param_target(ctx.project, ctx.focus, ctx.center_id, m.target)
                    {
                        events.push(ResolvedMidiEvent::SetParamNorm {
                            target: pt,
                            norm: m.map_normalized(raw_norm),
                        });
                    }
                }
            }
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => {
                if velocity == 0 {
                    self.handle_note_release(channel, note, ctx, &mut events);
                } else {
                    let user_matched: Vec<MidiMapping> = self
                        .bindings
                        .iter()
                        .filter(|b| b.source.matches_note(channel, note))
                        .cloned()
                        .collect();
                    let active: Vec<MidiMapping> = if !user_matched.is_empty() {
                        user_matched
                    } else {
                        self.profile
                            .mappings
                            .iter()
                            .filter(|b| b.source.matches_note(channel, note))
                            .cloned()
                            .collect()
                    };

                    if !active.is_empty() {
                        for m in &active {
                            self.apply_note_press_mapping(m, velocity, ctx, &mut events);
                        }
                    } else if !self.route_pad_mode_press(channel, note, ctx, &mut events) {
                        events.push(ResolvedMidiEvent::LiveNoteOn {
                            channel,
                            note,
                            velocity: (f32::from(velocity) / 127.0).clamp(0.0, 1.0),
                        });
                    }
                }
            }
            MidiMessage::NoteOff { channel, note } => {
                self.handle_note_release(channel, note, ctx, &mut events);
            }
            MidiMessage::Mmc { command } => {
                let act = match command {
                    0x01 => Some(MidiTransportAction::Stop),
                    0x02 | 0x09 => Some(MidiTransportAction::PlayPause),
                    0x06 => Some(MidiTransportAction::ToggleRecord),
                    _ => None,
                };
                if let Some(action) = act {
                    events.push(ResolvedMidiEvent::Transport(action));
                }
            }
            MidiMessage::ProgramChange { .. } => {}
        }

        (events, learned_changed)
    }

    fn apply_cc_mapping(
        &mut self,
        m: &MidiMapping,
        channel: u8,
        controller: u8,
        value: u8,
        ctx: &MidiDispatchCtx<'_>,
        events: &mut Vec<ResolvedMidiEvent>,
    ) {
        if let Some(pt) =
            Self::resolve_param_target(ctx.project, ctx.focus, ctx.center_id, m.target)
        {
            if let Some(delta) = m.mode.decode_relative_delta(value) {
                events.push(ResolvedMidiEvent::NudgeParam {
                    target: pt,
                    delta: i32::from(delta),
                });
                return;
            }
            let mapped = m.map_normalized(f32::from(value) / 127.0);
            if ctx.pickup_enabled && m.pickup && m.mode == MidiValueMode::Absolute {
                let key = (channel, controller);
                let is_latched = self.latched_cc.get(&key) == Some(&pt);
                if !is_latched {
                    let cur = read_base_target_norm(ctx.project, pt).unwrap_or(mapped);
                    let prev = self.last_cc_norm.get(&key).copied();
                    let near = (mapped - cur).abs() <= PICKUP_TOLERANCE;
                    let crossed = prev.is_some_and(|p| {
                        (p <= cur && mapped >= cur) || (p >= cur && mapped <= cur)
                    });
                    self.last_cc_norm.insert(key, mapped);
                    if near || crossed {
                        self.latched_cc.insert(key, pt);
                    } else {
                        return;
                    }
                } else {
                    self.last_cc_norm.insert(key, mapped);
                }
            }
            events.push(ResolvedMidiEvent::SetParamNorm {
                target: pt,
                norm: mapped,
            });
            return;
        }

        self.apply_discrete_target(m, value, events);
    }

    fn apply_note_press_mapping(
        &self,
        m: &MidiMapping,
        velocity: u8,
        ctx: &MidiDispatchCtx<'_>,
        events: &mut Vec<ResolvedMidiEvent>,
    ) {
        if let Some(pt) =
            Self::resolve_param_target(ctx.project, ctx.focus, ctx.center_id, m.target)
        {
            let norm = m.map_normalized(f32::from(velocity) / 127.0);
            events.push(ResolvedMidiEvent::SetParamNorm { target: pt, norm });
        } else {
            self.apply_discrete_target(m, velocity, events);
        }
    }

    fn apply_discrete_target(
        &self,
        m: &MidiMapping,
        raw_value: u8,
        events: &mut Vec<ResolvedMidiEvent>,
    ) {
        match m.target {
            MidiTarget::NodeMute { node } => match m.mode {
                MidiValueMode::Momentary => events.push(ResolvedMidiEvent::SetNodeMute {
                    node,
                    muted: Some(raw_value > 0),
                }),
                MidiValueMode::Absolute => events.push(ResolvedMidiEvent::SetNodeMute {
                    node,
                    muted: Some(m.map_normalized(f32::from(raw_value) / 127.0) >= 0.5),
                }),
                _ if raw_value > 0 => {
                    events.push(ResolvedMidiEvent::SetNodeMute { node, muted: None })
                }
                _ => {}
            },
            MidiTarget::NodeSolo { node } => match m.mode {
                MidiValueMode::Momentary => events.push(ResolvedMidiEvent::SetNodeSolo {
                    node,
                    solo: Some(raw_value > 0),
                }),
                MidiValueMode::Absolute => events.push(ResolvedMidiEvent::SetNodeSolo {
                    node,
                    solo: Some(m.map_normalized(f32::from(raw_value) / 127.0) >= 0.5),
                }),
                _ if raw_value > 0 => {
                    events.push(ResolvedMidiEvent::SetNodeSolo { node, solo: None })
                }
                _ => {}
            },
            MidiTarget::Transport { action } if raw_value > 0 => {
                events.push(ResolvedMidiEvent::Transport(action));
            }
            _ => {}
        }
    }

    fn handle_note_release(
        &self,
        channel: u8,
        note: u8,
        ctx: &MidiDispatchCtx<'_>,
        events: &mut Vec<ResolvedMidiEvent>,
    ) {
        let user_matched: Vec<&MidiMapping> = self
            .bindings
            .iter()
            .filter(|b| b.source.matches_note(channel, note))
            .collect();
        let active: Vec<&MidiMapping> = if !user_matched.is_empty() {
            user_matched
        } else {
            self.profile
                .mappings
                .iter()
                .filter(|b| b.source.matches_note(channel, note))
                .collect()
        };

        if !active.is_empty() {
            for m in active {
                if m.mode == MidiValueMode::Momentary {
                    self.apply_discrete_target(m, 0, events);
                }
            }
            return;
        }
        if self.is_non_note_pad(channel, note, ctx.pad_mode) {
            return;
        }
        events.push(ResolvedMidiEvent::LiveNoteOff { channel, note });
    }

    fn pad_index(&self, channel: u8, note: u8) -> Option<usize> {
        if self.profile.pad_channel.is_some_and(|pch| pch != channel) {
            return None;
        }
        self.profile.pad_notes.iter().position(|&pn| pn == note)
    }

    fn is_non_note_pad(&self, channel: u8, note: u8, pad_mode: MidiPadMode) -> bool {
        pad_mode != MidiPadMode::Notes && self.pad_index(channel, note).is_some()
    }

    fn route_pad_mode_press(
        &self,
        channel: u8,
        note: u8,
        ctx: &MidiDispatchCtx<'_>,
        events: &mut Vec<ResolvedMidiEvent>,
    ) -> bool {
        let Some(pad_idx) = self.pad_index(channel, note) else {
            return false;
        };
        match ctx.pad_mode {
            MidiPadMode::Notes => false,
            MidiPadMode::Sections => {
                events.push(ResolvedMidiEvent::Transport(
                    MidiTransportAction::CueSection(pad_idx as u8),
                ));
                true
            }
            MidiPadMode::Mutes => {
                let buses = LeafController::ordered_buses(ctx.project);
                if let Some(&bus_id) = buses.get(pad_idx) {
                    events.push(ResolvedMidiEvent::SetNodeMute {
                        node: bus_id,
                        muted: None,
                    });
                }
                true
            }
        }
    }

    /// Build the semantic bi-directional [`MidiFeedback`] snapshot for the active controller profile.
    #[allow(clippy::too_many_arguments)]
    pub fn build_feedback_snapshot(
        &self,
        project: &Project,
        timeline: &ScoreTimeline,
        focus: ClusterEndpoint,
        center_id: NodeId,
        playing: bool,
        vamp: bool,
        record_armed: bool,
        audition_active: bool,
        cued_section: Option<(NodeId, Option<u8>)>,
        current_step: u64,
        pad_mode: MidiPadMode,
        held_notes: &[u8],
    ) -> Vec<MidiFeedback> {
        if self.profile.feedback == FeedbackProtocol::None {
            return Vec::new();
        }
        let mut out = vec![
            MidiFeedback::TransportLed {
                kind: TransportLedKind::Loop,
                active: vamp,
            },
            MidiFeedback::TransportLed {
                kind: TransportLedKind::Stop,
                active: !playing,
            },
            MidiFeedback::TransportLed {
                kind: TransportLedKind::Play,
                active: playing,
            },
            MidiFeedback::TransportLed {
                kind: TransportLedKind::Record,
                active: record_armed,
            },
            MidiFeedback::TransportLed {
                kind: TransportLedKind::Tap,
                active: audition_active,
            },
        ];

        let active_span_idx = timeline.span_at_step(current_step).map(|s| s.index);
        let buses = LeafController::ordered_buses(project);
        for (pad_idx, &pad_note) in self.profile.pad_notes.iter().enumerate() {
            let (r, g, b) = match pad_mode {
                MidiPadMode::Sections => {
                    if let Some(sp) = timeline.spans.get(pad_idx) {
                        let is_cued = cued_section.is_some_and(|(sid, pass)| {
                            sid == sp.section_id && pass.is_none_or(|p| p == sp.pass)
                        });
                        if is_cued {
                            (127, 92, 0)
                        } else if active_span_idx == Some(pad_idx) {
                            (0, 127, 48)
                        } else {
                            (12, 32, 64)
                        }
                    } else {
                        (0, 0, 0)
                    }
                }
                MidiPadMode::Mutes => {
                    if let Some(&bid) = buses.get(pad_idx) {
                        if project.graph.node(bid).is_some_and(|n| n.muted) {
                            (96, 12, 12)
                        } else {
                            (0, 96, 112)
                        }
                    } else {
                        (0, 0, 0)
                    }
                }
                MidiPadMode::Notes => {
                    if held_notes.contains(&pad_note) {
                        (127, 127, 127)
                    } else {
                        (16, 24, 48)
                    }
                }
            };
            out.push(MidiFeedback::PadRgb {
                index: pad_idx as u8,
                r,
                g,
                b,
            });
        }

        if self.profile.feedback == FeedbackProtocol::ArturiaDaw {
            let focus_title = match focus {
                ClusterEndpoint::Node(nid) => project
                    .graph
                    .node(nid)
                    .map_or_else(|| format!("Node {nid}"), |n| n.name.clone()),
                ClusterEndpoint::FoldedGroup(gid) => project
                    .graph
                    .group(gid)
                    .map_or_else(|| format!("Group {gid}"), |g| g.name.clone()),
            };
            let state_tag = if playing { "PLAY" } else { "STOP" };
            out.push(MidiFeedback::Display {
                line1: focus_title,
                line2: format!("{:.1} BPM · {state_tag}", project.meta.bpm),
                value_bar: None,
            });
        }

        for (_, m) in self
            .bindings
            .iter()
            .map(|b| (true, b))
            .chain(self.profile.mappings.iter().map(|p| (false, p)))
        {
            if let MidiSource::Cc {
                channel: Some(ch),
                cc,
            } = m.source
            {
                if let Some(pt) = Self::resolve_param_target(project, focus, center_id, m.target) {
                    if let Some(norm) = read_base_target_norm(project, pt) {
                        let val = (norm.clamp(0.0, 1.0) * 127.0).round() as u8;
                        let item = MidiFeedback::CcValue {
                            channel: ch,
                            cc,
                            value: val,
                        };
                        if !out.iter().any(|existing| matches!(existing, MidiFeedback::CcValue { channel: ec, cc: ecc, .. } if *ec == ch && *ecc == cc)) {
                            out.push(item);
                        }
                    }
                }
            }
        }

        out
    }

    /// Emit only changed [`MidiFeedback`] messages (plus one-time `InitDawMode(true)` on `ArturiaDaw`).
    pub fn diff_feedback(&mut self, next_snapshot: Vec<MidiFeedback>) -> Vec<MidiFeedback> {
        let mut delta = Vec::new();
        if self.profile.feedback == FeedbackProtocol::ArturiaDaw && !self.daw_mode_initialized {
            self.daw_mode_initialized = true;
            delta.push(MidiFeedback::InitDawMode(true));
        }
        for item in &next_snapshot {
            if !self.last_feedback.contains(item) {
                delta.push(item.clone());
            }
        }
        self.last_feedback = next_snapshot;
        delta
    }
}

fn read_base_target_norm(project: &Project, target: ParamTarget) -> Option<f32> {
    match target {
        ParamTarget::Node { node, param } => project.graph.node(node)?.body.read_param_norm(param),
        ParamTarget::Wire { wire, param } => project.graph.wire(wire)?.read_param_norm(param),
    }
}
