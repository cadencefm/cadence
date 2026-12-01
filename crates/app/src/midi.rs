//! Graph-native MIDI Learn state, controller bindings, and live MIDI event monitor.

use cadence_core::graph::{NodeId, ParamTarget};
use cadence_core::midi_map::{MidiSource, MidiTransportAction, MidiValueMode};
use cadence_core::music::note_name;
use cadence_core::runtime::MidiMessage;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const MAX_MIDI_MONITOR_EVENTS: usize = 32;

/// Strongly typed destination target for MIDI Learn and controller bindings in [`crate::App`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphMidiTarget {
    Param { target: ParamTarget },
    Section { section: NodeId },
    MuteNode { node: NodeId },
    SoloNode { node: NodeId },
    Transport { action: MidiTransportAction },
}

impl GraphMidiTarget {
    #[inline]
    pub const fn param(target: ParamTarget) -> Self {
        Self::Param { target }
    }

    pub fn label(self) -> String {
        match self {
            Self::Param {
                target: ParamTarget::Node { node, param },
            } => format!("Node {node} · P{param}"),
            Self::Param {
                target: ParamTarget::Wire { wire, param },
            } => format!("Wire {wire} · P{param}"),
            Self::Section { section } => format!("Cue Section {section}"),
            Self::MuteNode { node } => format!("Mute Node {node}"),
            Self::SoloNode { node } => format!("Solo Node {node}"),
            Self::Transport { action } => format!("Transport · {}", action.label()),
        }
    }
}

/// Active MIDI hardware binding targeting a [`GraphMidiTarget`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphMidiBinding {
    pub id: u64,
    pub label: String,
    pub source: MidiSource,
    #[serde(default)]
    pub mode: MidiValueMode,
    pub target: GraphMidiTarget,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "default_one")]
    pub max: f32,
}

fn default_one() -> f32 {
    1.0
}

impl GraphMidiBinding {
    pub fn new(id: u64, source: MidiSource, mode: MidiValueMode, target: GraphMidiTarget) -> Self {
        Self {
            id,
            label: target.label(),
            source,
            mode,
            target,
            min: 0.0,
            max: 1.0,
        }
    }

    #[inline]
    pub fn map_norm(&self, raw_norm: f32) -> f32 {
        let t = raw_norm.clamp(0.0, 1.0);
        (self.min + t * (self.max - self.min)).clamp(0.0, 1.0)
    }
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
    TriggerTarget(GraphMidiTarget),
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

/// Session MIDI Learn state, active bindings, and live monitor log.
#[derive(Clone, Debug, Default)]
pub struct MidiState {
    pub learning: Option<GraphMidiTarget>,
    pub encoder_mode: MidiValueMode,
    pub bindings: Vec<GraphMidiBinding>,
    pub monitor_log: VecDeque<String>,
    next_id: u64,
}

impl MidiState {
    pub fn new() -> Self {
        Self {
            learning: None,
            encoder_mode: MidiValueMode::Absolute,
            bindings: Vec::new(),
            monitor_log: VecDeque::with_capacity(MAX_MIDI_MONITOR_EVENTS),
            next_id: 1,
        }
    }

    #[inline]
    pub fn arm_learn(&mut self, target: Option<GraphMidiTarget>) {
        self.learning = target;
    }

    pub fn bind(
        &mut self,
        source: MidiSource,
        mode: MidiValueMode,
        target: GraphMidiTarget,
    ) -> u64 {
        self.bindings
            .retain(|b| !(b.source == source && b.target == target));
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.bindings
            .push(GraphMidiBinding::new(id, source, mode, target));
        id
    }

    pub fn unbind(&mut self, id: u64) -> bool {
        let before = self.bindings.len();
        self.bindings.retain(|b| b.id != id);
        self.bindings.len() != before
    }

    pub fn prune_deleted_nodes(&mut self, exists_node: impl Fn(NodeId) -> bool) {
        self.bindings.retain(|b| match b.target {
            GraphMidiTarget::Param {
                target: ParamTarget::Node { node, .. },
            }
            | GraphMidiTarget::Section { section: node }
            | GraphMidiTarget::MuteNode { node }
            | GraphMidiTarget::SoloNode { node } => exists_node(node),
            GraphMidiTarget::Param {
                target: ParamTarget::Wire { .. },
            }
            | GraphMidiTarget::Transport { .. } => true,
        });
    }

    pub fn bindings_for_param(
        &self,
        target: ParamTarget,
    ) -> impl Iterator<Item = &GraphMidiBinding> {
        self.bindings
            .iter()
            .filter(move |b| b.target == GraphMidiTarget::Param { target })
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

    /// Process an incoming [`MidiMessage`], completing any armed MIDI Learn capture first.
    pub fn process_message(&mut self, msg: MidiMessage) -> Vec<ResolvedMidiEvent> {
        self.record_monitor(msg);

        if let Some(learn_target) = self.learning {
            let learned_source = match msg {
                MidiMessage::Control {
                    channel,
                    controller,
                    ..
                } => Some((
                    MidiSource::Cc {
                        channel: Some(channel),
                        cc: controller,
                    },
                    self.encoder_mode,
                )),
                MidiMessage::NoteOn { channel, note, .. } => Some((
                    MidiSource::Note {
                        channel: Some(channel),
                        note,
                    },
                    MidiValueMode::Toggle,
                )),
                MidiMessage::PitchBend { channel, .. } => Some((
                    MidiSource::PitchBend {
                        channel: Some(channel),
                    },
                    MidiValueMode::Absolute,
                )),
                _ => None,
            };
            if let Some((src, mode)) = learned_source {
                self.learning = None;
                self.bind(src, mode, learn_target);
            }
        }

        let mut events = Vec::new();
        match msg {
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => {
                for b in &self.bindings {
                    if !b.source.matches_cc(channel, controller) {
                        continue;
                    }
                    match b.target {
                        GraphMidiTarget::Param { target } => {
                            if let Some(delta) = b.mode.decode_relative_delta(value) {
                                events.push(ResolvedMidiEvent::NudgeParam {
                                    target,
                                    delta: i32::from(delta),
                                });
                            } else {
                                let norm = b.map_norm(f32::from(value) / 127.0);
                                events.push(ResolvedMidiEvent::SetParamNorm { target, norm });
                            }
                        }
                        other if value > 0 => events.push(ResolvedMidiEvent::TriggerTarget(other)),
                        _ => {}
                    }
                }
            }
            MidiMessage::PitchBend { channel, value } => {
                for b in &self.bindings {
                    if b.source.matches_pitch_bend(channel) {
                        if let GraphMidiTarget::Param { target } = b.target {
                            let raw_norm = ((f32::from(value) + 8192.0) / 16383.0).clamp(0.0, 1.0);
                            events.push(ResolvedMidiEvent::SetParamNorm {
                                target,
                                norm: b.map_norm(raw_norm),
                            });
                        }
                    }
                }
            }
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => {
                let mut consumed = false;
                for b in &self.bindings {
                    if b.source.matches_note(channel, note) {
                        consumed = true;
                        match b.target {
                            GraphMidiTarget::Param { target } => {
                                let norm = b.map_norm(f32::from(velocity) / 127.0);
                                events.push(ResolvedMidiEvent::SetParamNorm { target, norm });
                            }
                            other => events.push(ResolvedMidiEvent::TriggerTarget(other)),
                        }
                    }
                }
                if !consumed {
                    events.push(ResolvedMidiEvent::LiveNoteOn {
                        channel,
                        note,
                        velocity: (f32::from(velocity) / 127.0).clamp(0.0, 1.0),
                    });
                }
            }
            MidiMessage::NoteOff { channel, note } => {
                let bound = self
                    .bindings
                    .iter()
                    .any(|b| b.source.matches_note(channel, note));
                if !bound {
                    events.push(ResolvedMidiEvent::LiveNoteOff { channel, note });
                }
            }
            MidiMessage::Mmc { command } => {
                let act = match command {
                    0x01 => Some(MidiTransportAction::Stop),
                    0x02 | 0x09 => Some(MidiTransportAction::PlayPause),
                    0x06 => Some(MidiTransportAction::Record),
                    _ => None,
                };
                if let Some(action) = act {
                    events.push(ResolvedMidiEvent::TriggerTarget(
                        GraphMidiTarget::Transport { action },
                    ));
                }
            }
            MidiMessage::ProgramChange { .. } => {}
        }
        events
    }
}
