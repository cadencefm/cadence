//! Resolve exact voices and selected pitch cells on the authored material clock.
use super::*;
use crate::document::CoalesceKey;
use crate::editing::{
    event_contains_midi, remove_voice_slot, voice_pitch_mut, StepVoiceInfo, VoiceAdjustment,
};
use crate::editing::{NoteEdit, RhythmChange, StepEdit, StepVoiceSlot};
use cadence_core::domain::NoteGate;
use cadence_core::music::MAX_RETRIGGER;
use cadence_core::music::{ChordTone, MAX_CHORD_TONES};

impl SelectionPlan<'_> {
    pub(super) fn delete_voice(
        &self,
        step: usize,
        voice: usize,
        midi: Option<u8>,
    ) -> Result<EditDecision> {
        if !self.material.can_edit_current_node_notes() || step >= self.material.length() {
            return Ok(EditDecision::Unchanged);
        }
        let mut events = self.material.notes_at(step)?;
        let (root, scale) = self.material.key_at(step);
        let voices = step_voices_sorted_in_key(root, scale, &events);
        let Some(selected) = voices
            .get(voice)
            .filter(|v| midi.is_none_or(|pitch| pitch == v.midi))
        else {
            return Ok(EditDecision::Unchanged);
        };
        remove_voice_slot(&mut events, selected.slot);
        let remaining = step_voices_sorted_in_key(root, scale, &events);
        let voice = voice.min(remaining.len().saturating_sub(1));
        let label = editing::format_voice_readout(
            &remaining,
            voice,
            cadence_core::music::key_prefers_flats(root, scale),
        )
        .map_or_else(
            || format!("Step {} cleared", step + 1),
            |r| format!("Deleted voice · {r}"),
        );
        let edit = self.material.edits_for_notes_at_step(step, events)?;
        Ok(EditDecision::Write(
            SongEdit::new(vec![edit], label)
                .material()
                .focus(EditFocus::Voice {
                    step,
                    voice,
                    grouped: false,
                }),
        ))
    }

    pub(super) fn paint(&self, step: usize, midi: u8, gate: Option<f32>) -> Result<EditDecision> {
        ensure!(gate.is_none_or(f32::is_finite), "Gate must be finite");
        if !self.material.can_edit_current_node_notes() {
            return Ok(EditDecision::Notice(
                "Derived material is read-only · open a source or freeze to edit".into(),
            ));
        }
        ensure!(
            step < self.material.length() && midi <= 127,
            "Note is outside this material"
        );
        let mut events = self.material.notes_at(step)?;
        let (root, scale) = self.material.key_at(step);
        if let Some(voice) = step_voices_sorted_in_key(root, scale, &events)
            .iter()
            .position(|v| v.midi == midi)
        {
            return match gate {
                Some(gate) => self.adjust_pattern_voices(step, voice, VoiceAdjustment::Gate(gate)),
                None => Ok(EditDecision::Unchanged),
            };
        }
        let pitch = self.material.pitch_for_midi_at(step, midi);
        let note = NoteEvent::note(step as u32, pitch)
            .with_gate(gate.map_or(NoteGate::DEFAULT, NoteGate::clamped));
        let velocity = note.velocity;
        if let Some(event) = events.first_mut() {
            ensure!(
                event.chord.len() < MAX_CHORD_TONES,
                "Event already has maximum {} chord voices",
                MAX_CHORD_TONES + 1
            );
            event.chord.push(ChordTone {
                pitch,
                velocity,
                gate: note.gate,
            });
        } else {
            events.push(note);
        }
        let voice = step_voices_sorted_in_key(root, scale, &events)
            .iter()
            .position(|v| v.midi == midi)
            .context("Inserted note missing")?;
        let edit = self.material.edits_for_notes_at_step(step, events)?;
        let plan = SongEdit::single(self.document, edit)
            .material()
            .focus(EditFocus::Voice {
                step,
                voice,
                grouped: false,
            });
        Ok(EditDecision::WriteAndHear(
            self.drag_edit(plan),
            AuditionRequest::EditedNote {
                midi,
                velocity: velocity.as_f32(),
            },
        ))
    }

    /// Move or copy one captured voice, preserving its fractional onset.
    pub(super) fn move_note(
        &self,
        source: crate::pointer::PatternNoteSource,
        to_step: usize,
        to_midi: u8,
        operation: GroupOperation,
    ) -> Result<EditDecision> {
        let duplicate = matches!(operation, GroupOperation::Duplicate);
        if !self.material.can_edit_current_node_notes() {
            return Ok(EditDecision::Unchanged);
        }
        use crate::pointer::PatternNoteSource;
        let (src_step, from_voice, from_midi) = match source {
            PatternNoteSource::Hit { step, voice, midi } => (step, voice, midi),
            PatternNoteSource::Dragged { step, midi } => {
                if !self.drag.is_active()
                    || self.drag.edits_committed() == 0
                    || self.workspace.pattern_state().position.step() != step
                {
                    return Ok(EditDecision::Unchanged);
                }
                (step, self.workspace.pattern_state().position.voice(), midi)
            }
        };
        let max_step = self.material.length().saturating_sub(1);
        if src_step > max_step {
            return Ok(EditDecision::Unchanged);
        }
        let dst_step = to_step.min(max_step);
        let to_midi = to_midi.min(127);
        if src_step == dst_step && from_midi == to_midi {
            return Ok(EditDecision::Unchanged);
        }

        let mut src_events = self.material.notes_at(src_step)?;
        let (root_midi, scale) = self.material.key_at(src_step);
        let src_voices = step_voices_sorted_in_key(root_midi, scale, &src_events);
        let Some(&src_voice) = src_voices.get(from_voice).filter(|v| v.midi == from_midi) else {
            return Ok(EditDecision::Unchanged);
        };
        let new_pitch = self.material.pitch_for_midi_at(dst_step, to_midi);
        let (dst_root, dst_scale) = self.material.key_at(dst_step);
        let velocity = src_voice.properties.velocity.as_f32();
        let is_moved_voice = |voice: &StepVoiceInfo| {
            voice.midi == to_midi && voice.properties.offset == src_voice.properties.offset
        };
        let mut edits = Vec::with_capacity(2);
        let dst_events = if src_step == dst_step && !duplicate {
            if src_voices.iter().any(is_moved_voice) {
                return Ok(EditDecision::Unchanged);
            }
            *voice_pitch_mut(&mut src_events, src_voice.slot).context("Note missing")? = new_pitch;
            src_events
        } else {
            let mut dest = if src_step == dst_step {
                src_events
            } else {
                let events = self.material.notes_at(dst_step)?;
                if !duplicate {
                    if events.iter().any(|event| {
                        event.offset == src_voice.properties.offset
                            && event_contains_midi(event, dst_root, dst_scale, to_midi)
                    }) {
                        return Ok(EditDecision::Unchanged);
                    }
                    remove_voice_slot(&mut src_events, src_voice.slot);
                    edits.push(
                        self.material
                            .edits_for_notes_at_step(src_step, src_events)?,
                    );
                }
                events
            };
            insert_voice_into_step_events(
                dst_root,
                dst_scale,
                &mut dest,
                dst_step,
                new_pitch,
                src_voice.properties,
            );
            dest
        };
        let voice = step_voices_sorted_in_key(dst_root, dst_scale, &dst_events)
            .iter()
            .position(is_moved_voice)
            .context("Destination note missing")?;
        edits.push(
            self.material
                .edits_for_notes_at_step(dst_step, dst_events)?,
        );
        let prefers_flats = cadence_core::music::key_prefers_flats(dst_root, dst_scale);
        let name = cadence_core::music::note_name_in_key(to_midi, prefers_flats);
        let verb = if duplicate { "Duplicated" } else { "Moved" };
        let edit = SongEdit::new(
            edits,
            format!("{verb} note → step {} · {name}", dst_step + 1),
        )
        .material()
        .focus(EditFocus::Voice {
            step: dst_step,
            voice,
            grouped: false,
        });
        Ok(EditDecision::WriteAndHear(
            if duplicate {
                edit
            } else {
                self.drag_edit(edit)
            },
            AuditionRequest::EditedNote {
                midi: to_midi,
                velocity,
            },
        ))
    }

    /// A marquee identifies (step, pitch) cells, including chords and repeated
    /// hits. An unselected handle addresses just its exact sorted voice.
    pub(super) fn adjust_pattern_voices(
        &self,
        step: usize,
        voice: usize,
        adjustment: VoiceAdjustment,
    ) -> Result<EditDecision> {
        if step >= self.material.length() || !self.material.can_edit_current_node_notes() {
            return Ok(EditDecision::Unchanged);
        }
        let events = self.material.notes_at(step)?;
        let (root, scale) = self.material.key_at(step);
        let Some(&anchor) = step_voices_sorted_in_key(root, scale, &events).get(voice) else {
            return Ok(EditDecision::Unchanged);
        };
        let mut delta = adjustment.delta(anchor.properties)?;
        let selection = self.workspace.pattern_selection();
        let grouped = selection.matches_context(
            self.workspace.selection().node(),
            self.workspace.pattern_scope(),
        ) && selection.selected_notes.contains(&(step, anchor.midi));
        let (min, max) = adjustment.bounds();
        let mut changes = Vec::new();
        if grouped {
            let mut last_step = None;
            for &(s, _) in &selection.selected_notes {
                if last_step == Some(s) {
                    continue;
                }
                last_step = Some(s);
                let events = self.material.notes_at(s)?;
                let (root, scale) = self.material.key_at(s);
                let mut members = step_voices_sorted_in_key(root, scale, &events);
                members.retain(|v| selection.selected_notes.contains(&(s, v.midi)));
                for member in &members {
                    let value = adjustment.value(member.properties);
                    delta = delta.clamp(min - value, max - value);
                }
                if !members.is_empty() {
                    changes.push((s, events, members));
                }
            }
        } else {
            changes.push((step, events, vec![anchor]));
        }
        if delta.abs() < f32::EPSILON || changes.is_empty() {
            return Ok(EditDecision::Unchanged);
        }
        let mut edits = Vec::with_capacity(changes.len());
        let mut count = 0;
        for (s, mut events, voices) in changes {
            count += voices.len();
            for note in voices {
                adjustment.apply(&mut events, note, delta)?;
            }
            edits.push(self.material.edits_for_notes_at_step(s, events)?);
        }
        let label = match adjustment {
            VoiceAdjustment::Gate(_) => "Resized",
            VoiceAdjustment::Velocity(_) => "Adjusted velocity on",
        };
        let edit = SongEdit::new(
            edits,
            format!("{label} {count} note{}", if count == 1 { "" } else { "s" }),
        )
        .material()
        .focus(EditFocus::Voice {
            step,
            voice,
            grouped,
        });
        Ok(EditDecision::Write(self.drag_edit(edit)))
    }

    /// Set a `NodeBody::Values` point at `index`, clamping/quantizing according to the node's
    /// `ValueUnit` (`0.0..=1.0` for `Normalized`, integer `-63..=63` for `Degrees`).
    pub(super) fn value_point(&self, index: usize, value: f32) -> Result<EditDecision> {
        ensure!(value.is_finite(), "Value must be finite");
        let Some(node_id) = self.workspace.selection().node() else {
            return Ok(EditDecision::Unchanged);
        };
        let Some((unit, period)) = self
            .document
            .authored_project()
            .node(node_id)
            .and_then(|n| match &n.body {
                NodeBody::Values { unit, period, .. } => Some((*unit, *period as usize)),
                _ => None,
            })
        else {
            return Ok(EditDecision::Unchanged);
        };
        let step = index.min(period.saturating_sub(1));
        let clamped = match unit {
            ValueUnit::Normalized => value.clamp(0.0, 1.0),
            ValueUnit::Degrees => value.round().clamp(
                f32::from(*material::DEGREE_OFFSET.start()),
                f32::from(*material::DEGREE_OFFSET.end()),
            ),
        };
        let label = format!("Step {} value → {clamped:.2}", step + 1);
        let edit = SongEdit::new(
            vec![Edit::SetValue {
                node: node_id,
                step: step as u32,
                value: Some(clamped),
            }],
            label,
        )
        .material()
        .focus(EditFocus::Step(step));
        Ok(EditDecision::Write(self.drag_edit(edit)))
    }
}

impl SelectionPlan<'_> {
    pub(super) fn step(&self, node: Id, step: usize, change: StepEdit) -> Result<EditDecision> {
        let w = self.workspace;
        ensure!(
            w.selection().node() == Some(node) && step < self.material.length(),
            "Material target changed"
        );
        self.material.check()?;
        let project = self.document.authored_project();
        let scope = w.pattern_scope();
        let source = project.node(node).context("Material missing")?;
        let change = match change {
            StepEdit::Toggle if matches!(source.body, NodeBody::Rhythm { .. }) => {
                StepEdit::Rhythm(RhythmChange::Toggle)
            }
            other => other,
        };
        match change {
            StepEdit::Rhythm(action) => {
                let NodeBody::Rhythm { steps } = &source.body else {
                    bail!("Select a literal rhythm");
                };
                let current = *steps.get(step).context("Rhythm step missing")?;
                let active = match action {
                    RhythmChange::Clear => false,
                    RhythmChange::Toggle => !current,
                };
                Ok(EditDecision::Write(
                    self.document
                        .apply_set_rhythm(node, step, active)?
                        .material()
                        .focus(EditFocus::Step(step)),
                ))
            }
            StepEdit::Inherit => {
                let step = step as u32;
                let edit = match scope {
                    EditScope::Placement(id) => {
                        let place = self
                            .material
                            .placement()
                            .filter(|p| p.id == id)
                            .context("Placement missing")?;
                        if !place.exceptions.iter().any(|item| item.step == step) {
                            return Ok(EditDecision::Notice(format!(
                                "Step {} already inherits from node definition",
                                step + 1
                            )));
                        }
                        self.document.apply_set_exception(id, step, None)?
                    }
                    EditScope::Definition => {
                        let NodeBody::Variation { changes, .. } = &source.body else {
                            return Ok(EditDecision::Unchanged);
                        };
                        if !changes.iter().any(|item| item.step == step) {
                            return Ok(EditDecision::Notice(format!(
                                "Step {} already follows base node",
                                step + 1
                            )));
                        }
                        self.document.apply_set_variation_step(node, step, None)?
                    }
                };
                Ok(EditDecision::Write(edit.material()))
            }
            StepEdit::Toggle => {
                let edit = if matches!(source.body, NodeBody::Values { .. }) {
                    self.document.apply_set_value(node, step as u32, None)?
                } else {
                    let next = if self.material.notes_at(step)?.is_empty() {
                        vec![NoteEvent::note(
                            step as u32,
                            self.material.first_note_pitch(),
                        )]
                    } else {
                        Vec::new()
                    };
                    SongEdit::single(
                        self.document,
                        self.material.edits_for_notes_at_step(step, next)?,
                    )
                };
                Ok(EditDecision::Write(
                    edit.material().focus(EditFocus::Step(step)),
                ))
            }
            StepEdit::Stack => self.stack(step),
            StepEdit::Voice(change) => {
                use crate::editing::VoiceEdit;
                let mut events = self.material.notes_at(step)?;
                let (root, scale) = self.material.key_at(step);
                let voices = step_voices_sorted_in_key(root, scale, &events);
                let Some(&voice) = voices.get(w.pattern_state().position.voice()) else {
                    return Ok(EditDecision::Notice("Empty step · add a note first".into()));
                };
                let slot = voice.slot;
                let event = events
                    .get_mut(slot.event_index())
                    .context("Voice missing")?;
                let gesture = |repeat| Some((CoalesceKey::NodeStep { node, scope, step }, repeat));
                let mut label = None;
                let grouping = match change {
                    VoiceEdit::Condition(delta) => {
                        ensure!(
                            scope == EditScope::Definition,
                            "Step conditions apply to node definitions"
                        );
                        event.condition = event.condition.cycle(delta);
                        let name = if event.condition.is_always() {
                            "Always (1:1)".to_owned()
                        } else {
                            event.condition.label()
                        };
                        label = Some(format!("Step {} condition → {name}", step + 1));
                        None
                    }
                    VoiceEdit::Retrigger(delta) => {
                        event.retrigger = event
                            .retrigger
                            .saturating_add_signed(delta)
                            .clamp(1, MAX_RETRIGGER);
                        None
                    }
                    VoiceEdit::Offset {
                        direction,
                        grid,
                        repeat,
                    } => {
                        event.offset = editing::nudge_offset(event.offset, direction, grid);
                        gesture(repeat)
                    }
                    VoiceEdit::Sculpt(field, edit) => {
                        let key = CoalesceKey::NoteSculpt {
                            node,
                            scope,
                            step,
                            field,
                        };
                        let current = field.value(voice.properties);
                        let (value, group) = match edit {
                            NoteEdit::Step { delta, repeat } => (current + delta, gesture(repeat)),
                            NoteEdit::Nudge { direction, coarse } => {
                                (field.nudge(current, direction, coarse), Some((key, true)))
                            }
                            NoteEdit::Reset => (field.parameter().default_native(), None),
                            NoteEdit::Position(norm) => {
                                ensure!(norm.is_finite(), "Note adjustment must be finite");
                                (
                                    field.parameter().denormalize(norm),
                                    Some((self.drag.key(key), true)),
                                )
                            }
                        };
                        let written = field.write(&mut events, slot, value)?;
                        label = Some(format!(
                            "Step {} · {} → {}",
                            step + 1,
                            field.label(),
                            field.display(written)
                        ));
                        group
                    }
                };
                let mut edit = self.retrack(step, slot, events, label)?;
                if let Some((key, repeat)) = grouping {
                    edit = edit.gesture(key, repeat);
                }
                Ok(EditDecision::Write(edit))
            }
        }
    }

    fn retrack(
        &self,
        step: usize,
        slot: StepVoiceSlot,
        events: Vec<NoteEvent>,
        label: Option<String>,
    ) -> Result<SongEdit> {
        let (root, scale) = self.material.key_at(step);
        let voices = step_voices_sorted_in_key(root, scale, &events);
        let voice = voices
            .iter()
            .position(|v| v.slot == slot)
            .context("Edited voice missing")?;
        let label = label.unwrap_or_else(|| {
            let flats = cadence_core::music::key_prefers_flats(root, scale);
            let readout = editing::format_voice_readout(&voices, voice, flats).unwrap_or_default();
            format!("Step {} · {readout}", step + 1)
        });
        let edit = self.material.edits_for_notes_at_step(step, events)?;
        Ok(SongEdit::new(vec![edit], label)
            .material()
            .focus(EditFocus::Voice {
                step,
                voice,
                grouped: false,
            }))
    }

    fn stack(&self, step: usize) -> Result<EditDecision> {
        ensure!(
            self.material.can_edit_current_node_notes(),
            "Open a literal note source, variation or local occurrence first"
        );
        let mut events = self.material.notes_at(step)?;
        let step_u32 = step as u32;
        let (root_midi, scale) = self.material.key_at(step);
        let (target_slot, new_midi, new_vel) = if events.is_empty() {
            let ev = NoteEvent::note(step_u32, self.material.first_note_pitch());
            let midi = ev.pitch.midi(root_midi, scale);
            let vel = ev.velocity.as_f32();
            events.push(ev);
            (StepVoiceSlot::Event(0), midi, vel)
        } else {
            let voices = step_voices_sorted_in_key(root_midi, scale, &events);
            let highest = voices
                .last()
                .copied()
                .context("Active step has no voices")?;
            let owner_idx = highest.slot.event_index().min(events.len() - 1);
            ensure!(
                events[owner_idx].chord.len() < MAX_CHORD_TONES,
                "Event already has maximum {} chord voices",
                MAX_CHORD_TONES + 1
            );
            let pitch = match highest.pitch {
                Pitch::Degree { degree, .. } => Pitch::degree(degree).shifted_degrees(2),
                fixed @ Pitch::Midi(_) => fixed.nudged(1, false),
            };
            let tone = ChordTone {
                pitch,
                velocity: highest.properties.velocity,
                gate: highest.properties.gate,
            };
            events[owner_idx].chord.push(tone);
            let slot = StepVoiceSlot::Chord {
                event: owner_idx,
                tone: events[owner_idx].chord.len() - 1,
            };
            let midi = tone.pitch.midi(root_midi, scale);
            (slot, midi, tone.velocity.as_f32())
        };

        let edit = self.retrack(step, target_slot, events, None)?;
        Ok(EditDecision::WriteAndHear(
            edit,
            AuditionRequest::EditedNote {
                midi: new_midi,
                velocity: new_vel,
            },
        ))
    }
}
