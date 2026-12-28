//! Live MIDI Note + CC + Project Macro automation recording (`R`).
use crate::capture_session::MidiRecordingStep;
use crate::*;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::midi_map::MidiFeedback;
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

fn unique_label<'a>(base: &str, existing: impl Iterator<Item = &'a str>) -> String {
    crate::unique_name(base, existing, None)
}

impl App {
    /// Break the active MIDI CC recording undo-coalescing gesture (called on key press or record toggle).
    pub(crate) fn clear_midi_cc_rec_gesture(&mut self) {
        self.capture_mut().end_midi_gesture();
        self.break_coalesce();
    }

    /// Most recently recorded live MIDI CC automation target label (while recording is armed).
    pub fn midi_cc_last_recorded(&self) -> Option<&str> {
        self.midi().last_recorded_target()
    }

    /// Toggle live MIDI note + CC automation recording: step-entry when stopped,
    /// quantized note overdub & CC automation recording when playing.
    pub fn toggle_midi_record(&mut self) -> Outcome {
        let recording = self.capture_mut().toggle_midi_record();
        self.break_coalesce();
        self.set_status(if recording {
            if self.session().performance().playing {
                "● REC · NOTE+CC ON · play notes or move MIDI CCs to record automation".into()
            } else {
                "● MIDI STEP REC ON · play notes for step entry · start playback to record automation".into()
            }
        } else {
            self.midi().input_warning().map_or_else(
                || "MIDI Record off".into(),
                |warning| format!("MIDI Record off · {warning}"),
            )
        });
        let mut out = Outcome::default();
        out.midi_feedback.push(MidiFeedback::Display {
            line1: if recording {
                "REC NOTE+CC ON"
            } else {
                "MIDI REC OFF"
            }
            .into(),
            line2: if self.session().performance().playing {
                "Live Notes + CC"
            } else {
                "Step Entry"
            }
            .into(),
            value_bar: None,
        });
        self.sync_midi_feedback(&mut out);
        out
    }

    /// Overdub a literal curve, or create one for the first recorded point.
    fn build_lazy_cc_record_edits(
        &self,
        mod_target: ParamRef,
        base_label: &str,
        norm: f32,
        direct_edit: Option<Edit>,
    ) -> Result<(Id, u32, Vec<Edit>)> {
        let max_steps = cadence_core::material::MAX_SONG_STEPS as u32;
        let default_len = (self.doc().project().arrangement_steps() as u32).clamp(16, max_steps);
        let song_step = self.song_step_heard();
        let existing_mod = self.doc().project().driver(mod_target).cloned();

        let existing_values_node = existing_mod.as_ref().and_then(|m| {
            self.node(m.node).and_then(|n| match &n.body {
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
            let mut edits = Vec::with_capacity(2);
            edits.extend(direct_edit);
            edits.push(Edit::SetValue {
                node: node_id,
                step,
                value: Some(norm),
            });
            Ok((node_id, step, edits))
        } else {
            let step = (song_step % u64::from(default_len)) as u32;
            let fresh = self
                .doc()
                .fresh_ids(if existing_mod.is_some() { 1 } else { 2 })?;
            let node_id = fresh[0];
            let base = trim_name(base_label, 108);
            let node_name = unique_label(
                &base,
                self.doc()
                    .project()
                    .nodes
                    .iter()
                    .filter_map(|n| n.name.as_deref()),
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
                let mod_id = fresh[1];
                let mod_name = unique_label(
                    &base,
                    self.doc()
                        .project()
                        .modulations
                        .iter()
                        .map(|m| m.name.as_str()),
                );
                Modulation {
                    id: mod_id,
                    name: mod_name,
                    target: mod_target,
                    node: node_id,
                }
            };
            let mut edits = Vec::with_capacity(3);
            edits.extend(direct_edit);
            edits.push(Edit::PutNode { node });
            edits.push(Edit::PutModulation { modulation });
            Ok((node_id, step, edits))
        }
    }

    /// A rejected automation point leaves the live ride, take and undo gesture intact.
    fn record_automation_point(
        &mut self,
        target: ParamRef,
        norm: f32,
        direct_edit: Option<Edit>,
        target_label: String,
        formatted_value: &str,
    ) -> Result<Outcome> {
        let (node, step, edits) = self.build_lazy_cc_record_edits(
            target,
            &format!("{target_label} CC"),
            norm,
            direct_edit,
        )?;
        let label = format!(
            "Rec CC {target_label} = {formatted_value} @ step {}",
            step + 1
        );
        let now = Instant::now();
        let coalesce = self.midi().should_coalesce(now);
        let out = self.commit_midi_point(edits, label, target, node, coalesce)?;
        self.capture_mut()
            .accept_midi_gesture(now, Some(target_label));
        Ok(out)
    }

    /// Record a live incoming MIDI CC (or PitchBend) parameter move into a `Values` modulation lane
    /// during playback. Lazily creates a `Values` node + `Modulation` if none exists, overdubs
    /// sorted points at `song_step_heard() % node_len`, coalesces rapid consecutive ticks for
    /// atomic undo, and immediately refreshes live audio.
    pub(super) fn record_midi_cc_automation(
        &mut self,
        address: ParamRef,
        norm: f32,
    ) -> Result<Option<(Outcome, String, String)>> {
        if !address.is_automatable() || self.doc().project().validate_address(address).is_err() {
            return Ok(None);
        }
        let norm = norm.clamp(0.0, 1.0);
        let (native, short_name, mut val_str) =
            self.resolve_param_normalized_display(address, norm)?;
        let is_out_gain = address.is_out_gain();
        if is_out_gain {
            val_str = format!("{:.0}%", norm * 100.0);
        }

        // Direct `Out { Gain }` modulations multiply with the rack's base fader
        // (`OutGainScale`), so preserve the user's mix trim instead of clobbering `out.gain`.
        let direct = (!is_out_gain).then_some(Edit::SetParam {
            address,
            value: native,
        });
        let out =
            self.record_automation_point(address, norm, direct, short_name.clone(), &val_str)?;
        Ok(Some((out, short_name, val_str)))
    }

    /// Apply a normalized `0.0..=1.0` value to Project Macro `index` with smooth undo coalescing.
    /// Returns `(Outcome, macro_name, formatted_pct)`.
    pub(crate) fn apply_macro_value_midi(
        &mut self,
        index: u8,
        norm: f32,
    ) -> Result<(Outcome, String, String)> {
        let value = norm.clamp(0.0, 1.0);
        let name = self.doc().project().macro_control(index).map_or_else(
            || cadence_core::macros::MacroControl::default_name(index),
            |m| m.name.clone(),
        );
        let val_str = format!("{:.0}%", value * 100.0);
        let now = Instant::now();
        let coalesce = self.midi().should_coalesce(now);
        let out = self.set_macro_by_hand(index, value, coalesce)?;
        self.capture_mut().accept_midi_gesture(now, None);
        Ok((out, name, val_str))
    }

    /// Record a live incoming MIDI CC (or PitchBend) move on Project Macro `index` (`0..8`)
    /// directly into a `Values` lane targeting `ParamRef::Macro { index }` with coalesced undo.
    pub(super) fn record_midi_macro_automation(
        &mut self,
        index: u8,
        norm: f32,
    ) -> Result<(Outcome, String, String)> {
        let norm = norm.clamp(0.0, 1.0);
        let mod_target = ParamRef::Macro { index };
        let short_name = self.doc().project().macro_control(index).map_or_else(
            || cadence_core::macros::MacroControl::default_name(index),
            |m| m.name.clone(),
        );
        let val_str = format!("{:.0}%", norm * 100.0);
        let out = self.record_automation_point(
            mod_target,
            norm,
            Some(Edit::SetMacroValue { index, value: norm }),
            format!("M{} {short_name}", usize::from(index) + 1),
            &val_str,
        )?;
        Ok((out, short_name, val_str))
    }

    /// The phrase a played key records into: the focused Material Rack's, or the selected lane's.
    fn midi_record_target(&self) -> Result<Id> {
        let is_recordable_notes =
            |body: &NodeBody| matches!(body, NodeBody::Notes { .. } | NodeBody::Variation { .. });

        if self.pattern_canvas_focused() {
            let id = self
                .selected_node()
                .context("Select a literal Notes or Variation node for MIDI recording")?;
            let node = self.node(id).context("Node missing")?;
            ensure!(
                is_recordable_notes(&node.body),
                "Cannot MIDI-record into '{}' ({}) · select a Notes or Variation node",
                node.display_name(),
                kind_label(&node.body)
            );
            Ok(id)
        } else {
            self.selected_node()
                .filter(|&id| self.node(id).is_some_and(|n| is_recordable_notes(&n.body)))
                .or_else(|| {
                    // Fall back to the selected lane's first recordable Notes/Variation node.
                    let lane_id = self.selected_lane()?;
                    let lane = self.lane(lane_id)?;
                    for entry in &lane.launch {
                        if self
                            .node(entry.node)
                            .is_some_and(|n| is_recordable_notes(&n.body))
                        {
                            return Some(entry.node);
                        }
                    }
                    for placement in &lane.placements {
                        if self
                            .node(placement.node)
                            .is_some_and(|n| is_recordable_notes(&n.body))
                        {
                            return Some(placement.node);
                        }
                    }
                    None
                })
                .context("Select a literal Notes or Variation node for MIDI recording")
        }
    }

    /// Record a live MIDI NoteOn into the active literal `Notes` or `Variation` node
    /// (step-entry when stopped, quantized live recording with polyphonic chord stacking when playing).
    pub(super) fn record_midi_note(
        &mut self,
        midi: u8,
        vel: Velocity,
    ) -> Result<(Outcome, String)> {
        ensure!(
            self.workspace().phrase_scope().local_placement().is_none(),
            "Choose Source, Section or Visit to record notes"
        );
        // Keys played together make one chord, on the copy that took the first of them.
        let playing = self.session().performance().playing;
        let song_step = self.song_step_heard();
        let chord = self.midi().recorded_step().filter(|step| {
            playing
                && step.document == self.doc().identity()
                && step.pass == self.session().transport().pass()
                && step.transport == self.transport_step()
                && step.song == song_step
                && self.node(step.node).is_some()
        });
        let node_id = match chord {
            Some(step) => step.node,
            None => self.midi_record_target()?,
        };
        let is_variation = match &self.node(node_id).context("Node missing")?.body {
            NodeBody::Notes { .. } => false,
            NodeBody::Variation { .. } => true,
            _ => bail!("Node is not editable notes or variation"),
        };
        let node_len = self.node_period(node_id).max(1);

        let (step_idx, step_events, label) = if !playing {
            // A played key records the note it sounds: fixed for a kit, a degree otherwise.
            let pitch = self.pitch_for_midi(midi);
            let idx = self.cursor() % node_len;
            let event = NoteEvent::note(idx as u32, pitch).with_velocity(vel);
            self.set_cursor((idx + 1) % node_len);
            (
                idx as u32,
                vec![event],
                format!("Step {}/{node_len} ← {}", idx + 1, note_name(midi)),
            )
        } else {
            // While the song plays, the note is written so that it plays back as it was
            // played here: in the key at this step, under the harmony it will follow.
            let pitch = self.pitch_sounding_at(midi, song_step, node_id);
            let idx = ((song_step as usize) % node_len) as u32;
            let mut step_events = self.material_context().authored_notes_at(node_id, idx)?;
            if let Some(root) = step_events.first_mut().filter(|_| chord.is_some()) {
                if root.pitch == pitch {
                    root.velocity = vel;
                } else if let Some(tone) = root.chord.iter_mut().find(|tone| tone.pitch == pitch) {
                    tone.velocity = vel;
                } else {
                    ensure!(
                        root.chord.len() < MAX_CHORD_TONES,
                        "Chord is full at step {}",
                        idx + 1
                    );
                    root.chord.push(ChordTone {
                        pitch,
                        velocity: vel,
                        gate: NoteGate::DEFAULT,
                    });
                }
            } else {
                step_events = vec![NoteEvent::note(idx, pitch).with_velocity(vel)];
            }
            (
                idx,
                step_events,
                format!("Rec step {} ← {}", idx + 1, note_name(midi)),
            )
        };

        let edit = if is_variation {
            Edit::SetVariationStep {
                node: node_id,
                step: step_idx,
                events: Some(step_events),
            }
        } else {
            Edit::SetNote {
                node: node_id,
                step: step_idx,
                events: step_events,
            }
        };
        let transport = self.transport_step();
        let commit = match chord {
            Some(_) => App::commit_exactly,
            None => App::commit_to_copy,
        };
        let change = self.describe_edit(&edit);
        let (mut out, copy) = commit(self, vec![edit], change, Vec::new())?;
        let recorded_step = playing.then(|| MidiRecordingStep {
            document: self.doc().identity(),
            node: copy.unwrap_or(node_id),
            pass: self.session().transport().pass(),
            transport,
            song: song_step,
        });
        self.capture_mut().record_midi_step(recorded_step);
        self.set_status(label.clone());
        out.midi_feedback.push(MidiFeedback::Display {
            line1: "MIDI Record".into(),
            line2: label.clone(),
            value_bar: Some(vel.to_midi_u7()),
        });
        Ok((out, label))
    }
}
