//! Jam key classification, harmonic pitch voicing, micro-timed onset quantization,
//! and held-voice gate release helpers.

use super::{HeldJamVoice, JamCaptureOp, JamKeyId, JamStepResult};
use crate::action::HostCommand;
use crate::cluster::ClusterSolver;
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_core::graph::{
    ChordVoicing, GroupScope, InPort, NodeBody, NodeId, NoteSpan, OutPort, PitchSpec, Project,
    ScaleSpec,
};
use cadence_core::music::{DEFAULT_GATE, MAX_GATE_STEPS, MIN_GATE_STEPS};

/// 13-key chromatic QWERTY octave (`C`..`C+1` = semitone offsets `0..=12`).
pub const CHROMATIC_JAM_KEYS: [char; 13] = [
    'z', 's', 'x', 'd', 'c', 'v', 'g', 'b', 'h', 'n', 'j', 'm', ',',
];

pub(super) fn quantize_live_onset(current_step: u64, step_fraction: f32) -> (u64, i8) {
    let frac = if step_fraction.is_finite() {
        step_fraction.clamp(0.0, 0.999)
    } else {
        0.0
    };
    if frac >= 0.55 {
        (
            current_step.saturating_add(1),
            (((frac - 1.0) * 100.0).round() as i8).clamp(-45, 45),
        )
    } else {
        (current_step, ((frac * 100.0).round() as i8).clamp(-45, 45))
    }
}

pub(super) fn release_held_voice(
    voice: HeldJamVoice,
    current_step: u64,
    step_fraction: f32,
) -> JamStepResult {
    let mut commands = Vec::new();
    for midi_note in voice.midi_notes {
        commands.push(HostCommand::LiveNoteOff {
            target: voice.target,
            midi_note,
        });
    }
    let capture = voice.recorded_notes_node.map(|notes_node| {
        let held_steps = (current_step.saturating_sub(voice.press_step) as f32 + step_fraction)
            .clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
        let gate = if current_step > voice.press_step {
            held_steps
        } else {
            DEFAULT_GATE
        };
        JamCaptureOp::FinalizeGate {
            notes_node,
            step: voice.recorded_step,
            pitch: voice.pitch_spec,
            gate,
        }
    });
    JamStepResult {
        consumed: true,
        passthrough_global: false,
        commands,
        capture,
    }
}

pub(super) fn trace_downstream_voice(
    project: &Project,
    nid: NodeId,
    depth: usize,
) -> Option<NodeId> {
    if depth > 8 {
        return None;
    }
    let node = project.graph.node(nid)?;
    if matches!(
        node.body,
        NodeBody::Split(_) | NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
    ) {
        return Some(nid);
    }
    if let Some(gid) = node.group {
        if let Some(group) = project.graph.group(gid) {
            if matches!(group.scope, GroupScope::Poly { .. }) {
                return ClusterSolver::primary_group_member(&project.graph, gid);
            }
        }
    }
    for w in project.graph.wires().values() {
        if !w.muted
            && w.from == (nid, OutPort::Out)
            && matches!(
                w.to.1,
                InPort::AudioIn
                    | InPort::MainIn
                    | InPort::Events
                    | InPort::PitchCv
                    | InPort::TrigIn
            )
        {
            if let Some(found) = trace_downstream_voice(project, w.to.0, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

pub(super) fn classify_jam_key(key: KeyEvent) -> Option<JamKeyId> {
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

pub(super) fn is_accented_press(key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        return true;
    }
    matches!(
        key.code,
        KeyCode::Char(c) if c.is_ascii_uppercase() || matches!(c, '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*')
    )
}

pub(super) fn resolve_jam_pitches(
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
        JamKeyId::Midi { note, .. } => (vec![note], PitchSpec::Midi(note)),
    }
}

/// Build an upserted [`NoteSpan`] for live recording into a `Notes` node.
pub fn build_captured_note_span(step: u16, micro: i8, pitch: PitchSpec, velocity: f32) -> NoteSpan {
    let mut span = NoteSpan::at_step(step, pitch)
        .with_gate_steps(DEFAULT_GATE)
        .with_velocity(velocity.clamp(0.0, 1.0));
    span.set_micro_percent(micro.clamp(-45, 45), cadence_core::graph::MAX_PATTERN_TICKS);
    span
}
