//! Live Jam Performance HUD controller (`;` / `g -> p` / `Ctrl+Shift+j`):
//! 13-key chromatic piano (`z..m,`), `1..8` diatonic scale degrees + chord latch,
//! `<`/`>` octave, `-`/`=` velocity, `Shift`/`'` Accent (`1.0`), `Tab`/`Shift+Tab`
//! target rig cycler, `KeyEventKind::Release` gate tracking, and live capture into `Notes`.

pub mod voice;

pub use voice::{build_captured_note_span, CHROMATIC_JAM_KEYS};

use crate::action::HostCommand;
use crate::cluster::ClusterSolver;
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_core::graph::{
    ChordVoicing, ClusterEndpoint, GroupScope, NodeBody, NodeId, PitchSpec, Project, ScaleSpec,
};
use cadence_core::music::DEFAULT_VELOCITY;
use std::collections::BTreeMap;
use voice::{
    classify_jam_key, is_accented_press, quantize_live_onset, release_held_voice,
    resolve_jam_pitches, trace_downstream_voice,
};

/// Physical Jam or hardware MIDI key identifier normalized so `Release` / `NoteOff`
/// always matches `Press` / `NoteOn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JamKeyId {
    Chromatic(u8),
    Degree(u8),
    Midi { channel: u8, note: u8 },
}

/// Active held Jam or hardware MIDI voice awaiting `Release` / `NoteOff`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldJamVoice {
    pub target: NodeId,
    pub midi_notes: Vec<u8>,
    pub pitch_spec: PitchSpec,
    pub velocity: f32,
    pub press_step: u64,
    pub press_micro: i8,
    pub recorded_notes_node: Option<NodeId>,
    pub recorded_step: u16,
}

/// Captured note request emitted by [`JamController`] when `Record` is armed.
#[derive(Clone, Debug, PartialEq)]
pub enum JamCaptureOp {
    RecordOnset {
        target_synth: NodeId,
        step_offset: u64,
        micro: i8,
        pitch: PitchSpec,
        velocity: f32,
        key_id: JamKeyId,
    },
    FinalizeGate {
        notes_node: NodeId,
        step: u16,
        pitch: PitchSpec,
        gate: f32,
    },
}

/// Result of handling one [`KeyEvent`] inside [`JamController`].
#[derive(Clone, Debug, Default)]
pub struct JamStepResult {
    pub consumed: bool,
    pub passthrough_global: bool,
    pub commands: Vec<HostCommand>,
    pub capture: Option<JamCaptureOp>,
}

/// Jam Performance Overlay controller.
#[derive(Clone, Debug)]
pub struct JamController {
    pub open: bool,
    pub octave: i8,
    pub base_velocity: f32,
    pub accent_latch: bool,
    pub chord_latch: ChordVoicing,
    pub target_override: Option<NodeId>,
    pub held: BTreeMap<JamKeyId, HeldJamVoice>,
}

impl Default for JamController {
    fn default() -> Self {
        Self::new()
    }
}

impl JamController {
    pub const fn new() -> Self {
        Self {
            open: false,
            octave: 4,
            base_velocity: DEFAULT_VELOCITY,
            accent_latch: false,
            chord_latch: ChordVoicing::Single,
            target_override: None,
            held: BTreeMap::new(),
        }
    }

    #[inline]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) -> Vec<HostCommand> {
        if self.open {
            self.close()
        } else {
            self.open = true;
            Vec::new()
        }
    }

    pub fn close(&mut self) -> Vec<HostCommand> {
        self.open = false;
        self.release_all()
    }

    pub fn release_all(&mut self) -> Vec<HostCommand> {
        let mut cmds = Vec::new();
        for (_, voice) in std::mem::take(&mut self.held) {
            for midi_note in voice.midi_notes {
                cmds.push(HostCommand::LiveNoteOff {
                    target: voice.target,
                    midi_note,
                });
            }
        }
        cmds
    }

    pub fn cycle_chord_latch(&mut self) {
        self.chord_latch = match self.chord_latch {
            ChordVoicing::Single => ChordVoicing::Triad,
            ChordVoicing::Triad => ChordVoicing::Seventh,
            ChordVoicing::Seventh => ChordVoicing::Fifth,
            _ => ChordVoicing::Single,
        };
    }

    pub fn attach_recorded_node(&mut self, key_id: JamKeyId, notes_node: NodeId, step: u16) {
        if let Some(held) = self.held.get_mut(&key_id) {
            held.recorded_notes_node = Some(notes_node);
            held.recorded_step = step;
        }
    }

    /// Collect all playable synth, sampler, resonator, and `Split` drum kit target nodes
    /// in canonical `NodeId` order.
    pub fn playable_targets(project: &Project) -> Vec<NodeId> {
        let mut targets = Vec::new();
        for (&nid, node) in project.graph.nodes() {
            if matches!(node.body, NodeBody::Split(_)) && !targets.contains(&nid) {
                targets.push(nid);
            }
        }
        for (&gid, group) in project.graph.groups() {
            if matches!(group.scope, GroupScope::Poly { .. }) {
                if let Some(primary) = ClusterSolver::primary_group_member(&project.graph, gid) {
                    if !targets.contains(&primary) {
                        targets.push(primary);
                    }
                }
            }
        }
        for (&nid, node) in project.graph.nodes() {
            let is_voice = matches!(
                node.body,
                NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
            );
            if is_voice && node.group.is_none() && !targets.contains(&nid) {
                targets.push(nid);
            }
        }
        if targets.is_empty() {
            for (&nid, node) in project.graph.nodes() {
                if matches!(
                    node.body,
                    NodeBody::Vco(_)
                        | NodeBody::Sampler(_)
                        | NodeBody::Resonator(_)
                        | NodeBody::Split(_)
                ) {
                    targets.push(nid);
                }
            }
        }
        targets
    }

    /// Format the inline `[key]` Scale & Chord hint shown in the Jam HUD header.
    pub fn inline_scale_chord_hint(scale: &ScaleSpec, chord: ChordVoicing) -> String {
        let chord_name = match chord {
            ChordVoicing::Single => "Single",
            ChordVoicing::Fifth => "5th",
            ChordVoicing::Triad => "Triad",
            ChordVoicing::TriadInv1 => "Triad 1st",
            ChordVoicing::TriadInv2 => "Triad 2nd",
            ChordVoicing::Seventh => "7th",
            ChordVoicing::Ninth => "9th",
            ChordVoicing::Spread => "Spread",
        };
        format!(
            "{} {} [1..8] · [/] {chord_name}",
            cadence_core::music::note_name(scale.root_midi),
            scale.label()
        )
    }

    /// Resolve the active Jam target rig (`Tab` override, focused synth, or downstream of `Events`).
    pub fn resolve_target(
        &self,
        project: &Project,
        focus: ClusterEndpoint,
        center_id: NodeId,
    ) -> Option<NodeId> {
        let targets = Self::playable_targets(project);
        if let Some(ov) = self.target_override {
            if project.graph.node(ov).is_some() {
                return Some(ov);
            }
        }
        let seed = match focus {
            ClusterEndpoint::FoldedGroup(gid) => {
                ClusterSolver::primary_group_member(&project.graph, gid)
            }
            ClusterEndpoint::Node(nid) => Some(nid),
        }
        .unwrap_or(center_id);

        if let Some(found) = trace_downstream_voice(project, seed, 0) {
            return Some(found);
        }
        if seed != center_id {
            if let Some(found) = trace_downstream_voice(project, center_id, 0) {
                return Some(found);
            }
        }
        targets.first().copied()
    }

    pub fn cycle_target(
        &mut self,
        project: &Project,
        focus: ClusterEndpoint,
        center_id: NodeId,
        reverse: bool,
    ) -> Option<NodeId> {
        let targets = Self::playable_targets(project);
        if targets.is_empty() {
            return None;
        }
        let cur = self.resolve_target(project, focus, center_id);
        let idx = cur
            .and_then(|c| targets.iter().position(|&t| t == c))
            .unwrap_or(0) as isize;
        let step = if reverse { -1 } else { 1 };
        let next = targets[(idx + step).rem_euclid(targets.len() as isize) as usize];
        self.target_override = Some(next);
        Some(next)
    }

    /// Handle a [`KeyEvent`] (`Press`, `Repeat`, or `Release`) while Jam HUD is active.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_key(
        &mut self,
        raw_key: KeyEvent,
        sustain: bool,
        project: &Project,
        focus: ClusterEndpoint,
        center_id: NodeId,
        active_scale: &ScaleSpec,
        current_step: u64,
        step_fraction: f32,
        record_armed: bool,
    ) -> JamStepResult {
        if raw_key.kind == KeyEventKind::Release {
            if let Some(key_id) = classify_jam_key(raw_key) {
                if let Some(voice) = self.held.remove(&key_id) {
                    return release_held_voice(voice, current_step, step_fraction);
                }
            }
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }

        if raw_key.kind == KeyEventKind::Repeat && classify_jam_key(raw_key).is_some() {
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }

        if raw_key.code == KeyCode::Esc || raw_key.plain_char() == Some(';') {
            let commands = self.close();
            return JamStepResult {
                consumed: true,
                passthrough_global: false,
                commands,
                capture: None,
            };
        }

        if raw_key.code == KeyCode::Tab {
            self.cycle_target(project, focus, center_id, false);
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }
        if raw_key.code == KeyCode::BackTab {
            self.cycle_target(project, focus, center_id, true);
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }

        if (raw_key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && matches!(raw_key.code, KeyCode::Char('c' | 'C')))
            || matches!(raw_key.plain_char(), Some('/' | '0'))
        {
            self.cycle_chord_latch();
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }

        match raw_key.plain_char() {
            Some('<') => {
                self.octave = (self.octave - 1).clamp(0, 7);
                return JamStepResult {
                    consumed: true,
                    ..JamStepResult::default()
                };
            }
            Some('>') => {
                self.octave = (self.octave + 1).clamp(0, 7);
                return JamStepResult {
                    consumed: true,
                    ..JamStepResult::default()
                };
            }
            Some('-') => {
                self.base_velocity = ((self.base_velocity - 0.10) * 100.0).round() / 100.0;
                self.base_velocity = self.base_velocity.clamp(0.10, 1.0);
                return JamStepResult {
                    consumed: true,
                    ..JamStepResult::default()
                };
            }
            Some('=' | '+') => {
                self.base_velocity = ((self.base_velocity + 0.10) * 100.0).round() / 100.0;
                self.base_velocity = self.base_velocity.clamp(0.10, 1.0);
                return JamStepResult {
                    consumed: true,
                    ..JamStepResult::default()
                };
            }
            Some('\'' | '"') => {
                self.accent_latch = !self.accent_latch;
                return JamStepResult {
                    consumed: true,
                    ..JamStepResult::default()
                };
            }
            Some('t' | 'u' | 'U' | ':' | '?') => {
                return JamStepResult {
                    consumed: false,
                    passthrough_global: true,
                    ..JamStepResult::default()
                };
            }
            _ => {}
        }

        let Some(key_id) = classify_jam_key(raw_key) else {
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        };

        let accented = is_accented_press(raw_key) || self.accent_latch;
        let velocity = if accented { 1.0 } else { self.base_velocity };
        let (midi_notes, pitch_spec) =
            resolve_jam_pitches(key_id, self.octave, self.chord_latch, active_scale);

        let Some(target) = self.resolve_target(project, focus, center_id) else {
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        };

        let mut commands = Vec::new();
        if let Some(prev) = self.held.remove(&key_id) {
            for n in prev.midi_notes {
                commands.push(HostCommand::LiveNoteOff {
                    target: prev.target,
                    midi_note: n,
                });
            }
        }
        for &midi_note in &midi_notes {
            commands.push(HostCommand::LiveNoteOn {
                target,
                midi_note,
                velocity,
            });
        }

        let (quant_step, micro) = quantize_live_onset(current_step, step_fraction);
        if sustain {
            self.held.insert(
                key_id,
                HeldJamVoice {
                    target,
                    midi_notes,
                    pitch_spec,
                    velocity,
                    press_step: quant_step,
                    press_micro: micro,
                    recorded_notes_node: None,
                    recorded_step: 0,
                },
            );
        }

        let capture = record_armed.then_some(JamCaptureOp::RecordOnset {
            target_synth: target,
            step_offset: quant_step,
            micro,
            pitch: pitch_spec,
            velocity,
            key_id,
        });

        JamStepResult {
            consumed: true,
            passthrough_global: false,
            commands,
            capture,
        }
    }

    /// Route a hardware MIDI `NoteOn` (`Some(velocity)`) or `NoteOff` (`None`) through the
    /// exact quantized live-capture and gate-release pipeline used by QWERTY Jam performance.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_midi_note(
        &mut self,
        channel: u8,
        note: u8,
        velocity_opt: Option<f32>,
        project: &Project,
        focus: ClusterEndpoint,
        center_id: NodeId,
        current_step: u64,
        step_fraction: f32,
        record_armed: bool,
    ) -> JamStepResult {
        let key_id = JamKeyId::Midi { channel, note };
        let Some(vel_raw) = velocity_opt else {
            if let Some(voice) = self.held.remove(&key_id) {
                return release_held_voice(voice, current_step, step_fraction);
            }
            let commands = self
                .resolve_target(project, focus, center_id)
                .into_iter()
                .map(|target| HostCommand::LiveNoteOff {
                    target,
                    midi_note: note,
                })
                .collect();
            return JamStepResult {
                consumed: true,
                passthrough_global: false,
                commands,
                capture: None,
            };
        };

        let Some(target) = self.resolve_target(project, focus, center_id) else {
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        };

        let velocity = vel_raw.clamp(0.0, 1.0);
        let pitch_spec = PitchSpec::Midi(note);
        let mut commands = Vec::new();
        if let Some(prev) = self.held.remove(&key_id) {
            for n in prev.midi_notes {
                commands.push(HostCommand::LiveNoteOff {
                    target: prev.target,
                    midi_note: n,
                });
            }
        }
        commands.push(HostCommand::LiveNoteOn {
            target,
            midi_note: note,
            velocity,
        });

        let (quant_step, micro) = quantize_live_onset(current_step, step_fraction);
        self.held.insert(
            key_id,
            HeldJamVoice {
                target,
                midi_notes: vec![note],
                pitch_spec,
                velocity,
                press_step: quant_step,
                press_micro: micro,
                recorded_notes_node: None,
                recorded_step: 0,
            },
        );
        let capture = record_armed.then_some(JamCaptureOp::RecordOnset {
            target_synth: target,
            step_offset: quant_step,
            micro,
            pitch: pitch_spec,
            velocity,
            key_id,
        });
        JamStepResult {
            consumed: true,
            passthrough_global: false,
            commands,
            capture,
        }
    }
}
