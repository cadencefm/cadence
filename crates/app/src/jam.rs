//! Live Jam Performance HUD controller (`;` / `g -> p` / `Ctrl+Shift+j`):
//! 13-key chromatic piano (`z..m,`), `1..8` diatonic scale degrees + chord latch,
//! `<`/`>` octave, `-`/`=` velocity, `Shift`/`'` Accent (`1.0`), `Tab`/`Shift+Tab`
//! target rig cycler, `KeyEventKind::Release` gate tracking, and live capture into `Notes`.

use crate::action::HostCommand;
use crate::cluster::ClusterSolver;
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_core::graph::{
    ChordVoicing, ClusterEndpoint, GroupScope, InPort, NodeBody, NodeId, NoteSpan, OutPort,
    PitchSpec, Project, ScaleSpec,
};
use cadence_core::music::{DEFAULT_GATE, DEFAULT_VELOCITY, MAX_GATE_STEPS, MIN_GATE_STEPS};
use std::collections::BTreeMap;

/// 13-key chromatic QWERTY octave (`C`..`C+1` = semitone offsets `0..=12`).
pub const CHROMATIC_JAM_KEYS: [char; 13] = [
    'z', 's', 'x', 'd', 'c', 'v', 'g', 'b', 'h', 'n', 'j', 'm', ',',
];

/// Physical Jam key identifier normalized so `Release` always matches `Press`
/// even if `Shift` changed between press and release.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JamKeyId {
    Chromatic(u8),
    Degree(u8),
}

/// Active held Jam note awaiting `KeyEventKind::Release`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldJamVoice {
    pub target: NodeId,
    pub midi_notes: Vec<u8>,
    pub pitch_spec: PitchSpec,
    pub velocity: f32,
    pub press_step: u64,
    pub press_micro: i8,
    pub recorded_notes_node: Option<NodeId>,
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
            held.press_step = u64::from(step);
        }
    }

    /// Collect all playable synth / kit target nodes in canonical `NodeId` order.
    pub fn playable_targets(project: &Project) -> Vec<NodeId> {
        let mut targets = Vec::new();
        for (&gid, group) in project.graph.groups() {
            if matches!(
                group.scope,
                GroupScope::Poly { .. } | GroupScope::Kit { .. }
            ) {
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
                    NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
                ) {
                    targets.push(nid);
                }
            }
        }
        targets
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
        // 1. Always process key releases first so held voices never stick.
        if raw_key.kind == KeyEventKind::Release {
            if let Some(key_id) = classify_jam_key(raw_key) {
                if let Some(voice) = self.held.remove(&key_id) {
                    let mut commands = Vec::new();
                    for midi_note in voice.midi_notes {
                        commands.push(HostCommand::LiveNoteOff {
                            target: voice.target,
                            midi_note,
                        });
                    }
                    let capture = voice.recorded_notes_node.map(|notes_node| {
                        let held_steps = (current_step.saturating_sub(voice.press_step) as f32
                            + step_fraction)
                            .clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
                        let gate = if current_step > voice.press_step {
                            held_steps
                        } else {
                            DEFAULT_GATE
                        };
                        JamCaptureOp::FinalizeGate {
                            notes_node,
                            step: voice.press_step as u16,
                            pitch: voice.pitch_spec,
                            gate,
                        }
                    });
                    return JamStepResult {
                        consumed: true,
                        passthrough_global: false,
                        commands,
                        capture,
                    };
                }
            }
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }

        // Ignore OS auto-repeats on held performance keys so envelopes do not machine-gun.
        if raw_key.kind == KeyEventKind::Repeat && classify_jam_key(raw_key).is_some() {
            return JamStepResult {
                consumed: true,
                ..JamStepResult::default()
            };
        }

        // Close Jam HUD on `Esc` or `;`.
        if raw_key.code == KeyCode::Esc || raw_key.plain_char() == Some(';') {
            let commands = self.close();
            return JamStepResult {
                consumed: true,
                passthrough_global: false,
                commands,
                capture: None,
            };
        }

        // Target synth cycler (`Tab` / `Shift+Tab`).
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

        // Chord Latch (`Ctrl+c`, `Alt+c`, `/`, or `0`).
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

        // Expressive modifiers (`<`/`>`, `-`/`=`, `'` Accent toggle).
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
            // Allow Transport (`t`), Undo/Redo (`u`/`U`), Palette (`:`), and Help (`?`) passthrough!
            Some('t' | 'u' | 'U' | ':' | '?') => {
                return JamStepResult {
                    consumed: false,
                    passthrough_global: true,
                    ..JamStepResult::default()
                };
            }
            _ => {}
        }

        // Playable chromatic (`z..m,`) or scale-degree (`1..8`) note onset!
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
        // Cleanly release any previous voice on this physical key before retriggering.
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

        let frac = if step_fraction.is_finite() {
            step_fraction.clamp(0.0, 0.999)
        } else {
            0.0
        };
        let (quant_step, micro) = if frac >= 0.55 {
            (
                current_step.saturating_add(1),
                (((frac - 1.0) * 100.0).round() as i8).clamp(-45, 45),
            )
        } else {
            (current_step, ((frac * 100.0).round() as i8).clamp(-45, 45))
        };

        if sustain {
            self.held.insert(
                key_id,
                HeldJamVoice {
                    target,
                    midi_notes: midi_notes.clone(),
                    pitch_spec,
                    velocity,
                    press_step: quant_step,
                    press_micro: micro,
                    recorded_notes_node: None,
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
}

fn trace_downstream_voice(project: &Project, nid: NodeId, depth: usize) -> Option<NodeId> {
    if depth > 8 {
        return None;
    }
    let node = project.graph.node(nid)?;
    if matches!(
        node.body,
        NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
    ) {
        return Some(nid);
    }
    if let Some(gid) = node.group {
        if let Some(group) = project.graph.group(gid) {
            if matches!(
                group.scope,
                GroupScope::Poly { .. } | GroupScope::Kit { .. }
            ) {
                return ClusterSolver::primary_group_member(&project.graph, gid);
            }
        }
    }
    for w in project.graph.wires().values() {
        if !w.muted
            && w.from == (nid, OutPort::Out)
            && matches!(
                w.to.1,
                InPort::AudioIn | InPort::MainIn | InPort::PitchCv | InPort::TrigIn
            )
        {
            if let Some(found) = trace_downstream_voice(project, w.to.0, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn classify_jam_key(key: KeyEvent) -> Option<JamKeyId> {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let KeyCode::Char(ch) = key.code else {
        return None;
    };
    let lower = ch.to_ascii_lowercase();
    if key.kind == KeyEventKind::Release && ch == '<' {
        return Some(JamKeyId::Chromatic(12));
    }
    if let Some(semi) = CHROMATIC_JAM_KEYS.iter().position(|&k| k == lower) {
        return Some(JamKeyId::Chromatic(semi as u8));
    }
    // Note: `,` shifts to `<` for octave down on press, EXCEPT on Release if Shift was held on `,`:
    let degree = match ch {
        '1' | '!' => Some(1),
        '2' | '@' => Some(2),
        '3' | '#' => Some(3),
        '4' | '$' => Some(4),
        '5' | '%' => Some(5),
        '6' | '^' => Some(6),
        '7' | '&' => Some(7),
        '8' | '*' => Some(8),
        _ => None,
    };
    degree.map(JamKeyId::Degree)
}

fn is_accented_press(key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        return true;
    }
    matches!(
        key.code,
        KeyCode::Char(c) if c.is_ascii_uppercase() || matches!(c, '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*')
    )
}

fn resolve_jam_pitches(
    key_id: JamKeyId,
    octave: i8,
    chord_latch: ChordVoicing,
    scale: &ScaleSpec,
) -> (Vec<u8>, PitchSpec) {
    match key_id {
        JamKeyId::Chromatic(semi) => {
            let base = (i16::from(octave) + 1) * 12 + i16::from(semi);
            let midi = base.clamp(0, 127) as u8;
            (vec![midi], PitchSpec::Midi(midi))
        }
        JamKeyId::Degree(deg) => {
            let oct_offset = octave - 4;
            let mut midis = Vec::with_capacity(chord_latch.voice_count());
            for &off in chord_latch.degree_offsets() {
                let d = i16::from(deg) + i16::from(off);
                let midi = scale.degree_to_midi(d, 0, oct_offset);
                if !midis.contains(&midi) {
                    midis.push(midi);
                }
            }
            let spec = PitchSpec::Degree {
                degree: deg as i8,
                accidental: 0,
                octave: oct_offset.clamp(-5, 5),
                chord: chord_latch,
            };
            (midis, spec)
        }
    }
}

/// Build an upserted [`NoteSpan`] for live recording into a `Notes` node.
pub fn build_captured_note_span(step: u16, micro: i8, pitch: PitchSpec, velocity: f32) -> NoteSpan {
    NoteSpan {
        step,
        micro: micro.clamp(-45, 45),
        gate: DEFAULT_GATE,
        pitch,
        velocity: velocity.clamp(0.0, 1.0),
        probability: 1.0,
        ratchet: 1,
        slide: false,
        locks: Vec::new(),
    }
}
