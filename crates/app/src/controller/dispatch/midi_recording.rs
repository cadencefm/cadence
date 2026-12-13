//! Plan a controller performance against the authored song before updating recording cursors.
use super::parameters::Change;
use super::*;
use crate::capture_session::MidiRecordingStep;
use crate::document::SongEdit;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::music::{note_name, ChordTone, MAX_CHORD_TONES};
use std::time::Instant;

fn trim_name(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        trimmed.chars().take(max_chars).collect()
    }
}

pub(super) struct RecordedControl {
    pub change: Change,
    pub recorded: Option<String>,
    pub time: Instant,
}

impl RecordedControl {
    pub(super) fn prepare(
        playback: &Playback,
        params: Parameters<'_>,
        state: &MidiState,
        control: midi::ControlMove,
    ) -> Result<Self> {
        let time = Instant::now();
        let continuing = state.should_coalesce(time);
        let target = control.address;
        let norm = control.position;
        if params.param_is_disabled_in_ui(target) {
            return Ok(Self {
                change: Change::Notice("No sample loaded · assign a WAV first".into()),
                recorded: None,
                time,
            });
        }
        let project = playback.document().authored_project();
        let record = control.continuous
            && state.recording()
            && playback.playing()
            && target.is_automatable()
            && (matches!(target, ParamRef::Macro { .. })
                || project.validate_address(target).is_ok());
        if !record {
            return Ok(Self {
                change: params.controller_position(target, norm, continuing)?,
                recorded: None,
                time,
            });
        }
        let (direct_edits, label, formatted) = match target {
            ParamRef::Macro { index } => {
                let name = project.macro_control(index).map_or_else(
                    || cadence_core::macros::MacroControl::default_name(index),
                    |m| m.name.clone(),
                );
                (
                    params.param_edits(target, norm)?,
                    format!("M{} {name}", index + 1),
                    format!("{:.0}%", norm * 100.0),
                )
            }
            _ => {
                let (native, name, value) =
                    params.resolve_param_normalized_display(target, norm)?;
                if target.is_out_gain() {
                    (Vec::new(), name, format!("{:.0}%", norm * 100.0))
                } else {
                    (params.param_edits(target, native)?, name, value)
                }
            }
        };
        let (node, step, edits) = Self::build_lazy_cc_record_edits(
            playback.document(),
            playback.song_step_heard(),
            target,
            &format!("{label} CC"),
            norm,
            direct_edits,
        )?;
        let batch = SongEdit::midi_point(
            edits,
            format!("Rec CC {label} = {formatted} @ step {}", step + 1),
            target,
            node,
            continuing,
            playback.performance(),
        );
        Ok(Self {
            change: Change::Write(batch),
            recorded: Some(label),
            time,
        })
    }
    /// Overdub a literal curve, or create one for the first recorded point.
    fn build_lazy_cc_record_edits(
        doc: &Document,
        song_step: u64,
        mod_target: ParamRef,
        base_label: &str,
        norm: f32,
        direct_edits: Vec<Edit>,
    ) -> Result<(Id, u32, Vec<Edit>)> {
        let project = doc.authored_project();
        let max_steps = cadence_core::material::MAX_SONG_STEPS as u32;
        let default_len = (project.arrangement_steps() as u32).clamp(16, max_steps);

        let existing_mod = project.driver(mod_target).cloned();

        let existing_values_node = existing_mod.as_ref().and_then(|m| {
            project.node(m.node).and_then(|n| match &n.body {
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period,
                    ..
                } => Some((n.id, (*period).max(1))),
                _ => None,
            })
        });

        if let Some((node_id, node_len)) = existing_values_node {
            let step = (song_step % u64::from(node_len)) as u32;
            let mut edits = Vec::with_capacity(direct_edits.len() + 1);
            edits.extend(direct_edits);
            edits.push(Edit::SetValue {
                node: node_id,
                step,
                value: Some(norm),
            });
            Ok((node_id, step, edits))
        } else {
            let step = (song_step % u64::from(default_len)) as u32;
            let mut ids = doc.transaction_ids();
            let node_id = ids.allocate()?;
            let base = trim_name(base_label, 108);
            let node_name = crate::unique_name(
                &base,
                project.nodes.iter().filter_map(|n| n.name.as_deref()),
                None,
            );
            let node = Node::named(
                node_id,
                node_name,
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: default_len,
                    mode: ValueMode::Ramp,
                    points: vec![ValuePoint { step, value: norm }],
                },
            );
            let modulation = if let Some(mut existing) = existing_mod {
                existing.node = node_id;
                existing
            } else {
                let mod_id = ids.allocate()?;
                let mod_name = crate::unique_name(
                    &base,
                    project.modulations.iter().map(|m| m.name.as_str()),
                    None,
                );
                Modulation {
                    id: mod_id,
                    name: mod_name,
                    target: mod_target,
                    node: node_id,
                }
            };
            let mut edits = Vec::with_capacity(direct_edits.len() + 2);
            edits.extend(direct_edits);
            edits.push(Edit::PutNode { node });
            edits.push(Edit::PutModulation { modulation });
            Ok((node_id, step, edits))
        }
    }
}

pub(super) struct RecordedNote {
    pub edit: SongEdit,
    pub step: Option<MidiRecordingStep>,
    pub advance: Option<usize>,
    pub label: String,
}
impl RecordedNote {
    /// Outside the Material Rack, step entry prefers the selected definition,
    /// then a launchable or song placement on the selected lane.
    fn midi_definition(
        w: &workspace::Workspace,
        project: &Project,
        context: &workspace::MaterialContext<'_>,
    ) -> Result<Id> {
        let lane = w.selection().lane().and_then(|id| project.lane(id));
        w.selection()
            .node()
            .into_iter()
            .chain(lane.into_iter().flat_map(|lane| {
                lane.launch
                    .iter()
                    .map(|entry| entry.node)
                    .chain(lane.placements.iter().map(|placement| placement.node))
            }))
            .find(|&node| context.for_definition(node).can_edit_current_node_notes())
            .context("Select a Notes or Variation node for MIDI recording")
    }

    /// Step entry and quantized recording write through the same selected
    /// stage and authorship scope as a piano-roll edit.
    pub(super) fn prepare(
        playback: &Playback,
        w: &workspace::Workspace,
        state: &MidiState,
        midi: u8,
        velocity: Velocity,
        attack_lane: Option<Id>,
    ) -> Result<Self> {
        let doc = playback.document();
        let project = doc.authored_project();
        let mut context = w.material_context(project);
        let focused = w.pattern_canvas_focused();
        let (node, scope) = if focused {
            context.check()?;
            if let Some(lane) = context.lane_id() {
                ensure!(
                    attack_lane == Some(lane),
                    "The played lane differs from the held placement"
                );
            }
            ensure!(
                context.can_edit_current_node_notes(),
                "Select editable note material for MIDI recording"
            );
            (
                w.selection()
                    .node()
                    .context("Select a Material Rack stage")?,
                w.material_state().edit_scope,
            )
        } else {
            let node = Self::midi_definition(w, project, &context)?;
            context = context.for_definition(node);
            (node, MaterialEditScope::SharedSource)
        };

        let length = context.length();
        let (index, pitch, live_step) = if playback.playing() {
            let transport = playback.transport_step();
            let song = playback
                .song_position_opt(transport)
                .context("No active song step")?;
            if let Some(lane) = context.lane_id() {
                ensure!(
                    playback.performance().lane_state(lane).is_none(),
                    "The lane is playing a live override"
                );
            }
            let (index, pitch) = context.recording_note(
                song,
                playback.performance().live_values(),
                midi,
                attack_lane,
            )?;
            let key = MidiRecordingStep::new(doc.identity(), node, scope, index, transport, song);
            (index, pitch, Some(key))
        } else {
            let index = w.pattern_state().position.step() % length;
            (index, context.pitch_for_midi_at(index, midi), None)
        };

        let mut events = if live_step.is_some() && state.recorded_step() == live_step {
            context.notes_at(index)?
        } else {
            Vec::new()
        };
        if let Some(root) = events.first_mut() {
            if root.pitch == pitch {
                root.velocity = velocity;
            } else if let Some(tone) = root.chord.iter_mut().find(|tone| tone.pitch == pitch) {
                tone.velocity = velocity;
            } else {
                ensure!(
                    root.chord.len() < MAX_CHORD_TONES,
                    "Chord is full at step {}",
                    index + 1
                );
                root.chord.push(ChordTone {
                    pitch,
                    velocity,
                    gate: NoteGate::DEFAULT,
                });
            }
        } else {
            events.push(NoteEvent::note(u32::try_from(index)?, pitch).with_velocity(velocity));
        }

        let edit = context.edits_for_notes_at_step(index, events)?;

        let label = if live_step.is_some() {
            format!("Rec step {} ← {}", index + 1, note_name(midi))
        } else {
            format!("Step {}/{length} ← {}", index + 1, note_name(midi))
        };
        Ok(Self {
            edit: SongEdit::single(doc, edit).material(),
            step: live_step,
            advance: live_step.is_none().then(|| (index + 1) % length),
            label,
        })
    }
}
