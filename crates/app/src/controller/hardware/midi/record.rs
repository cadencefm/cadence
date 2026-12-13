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
        self.hardware.capture.end_midi_gesture();
        self.finish_gesture();
    }

    /// Most recently recorded live MIDI CC automation target label (while recording is armed).
    pub fn midi_cc_last_recorded(&self) -> Option<&str> {
        self.midi().last_recorded_target()
    }

    /// Toggle live MIDI note + CC automation recording: step-entry when stopped,
    /// quantized note overdub & CC automation recording when playing.
    pub fn toggle_midi_record(&mut self) -> Outcome {
        let recording = self.hardware.capture.toggle_midi_record();
        self.finish_gesture();
        self.set_status(if recording {
            if self.live().playing {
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
            line2: if self.live().playing {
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
        let default_len = (self.project().arrangement_steps() as u32).clamp(16, max_steps);
        let song_step = self.song_step_heard();
        let existing_mod = self.project().driver(mod_target).cloned();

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
                .document()
                .fresh_ids(if existing_mod.is_some() { 1 } else { 2 })?;
            let node_id = fresh[0];
            let base = trim_name(base_label, 108);
            let node_name = unique_label(
                &base,
                self.project()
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
                    self.project().modulations.iter().map(|m| m.name.as_str()),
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
        let out = self.apply(Write::ControllerPoint(edits, label, target, node, coalesce))?;
        self.hardware
            .capture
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
        if !address.is_automatable() || self.project().validate_address(address).is_err() {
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
        let name = self.project().macro_control(index).map_or_else(
            || cadence_core::macros::MacroControl::default_name(index),
            |m| m.name.clone(),
        );
        let val_str = format!("{:.0}%", value * 100.0);
        let now = Instant::now();
        let coalesce = self.midi().should_coalesce(now);
        let out = self.apply(Request::MacroPosition(
            index,
            value,
            coalesce.then_some(crate::document::CoalesceKey::Macro(index)),
        ))?;
        self.hardware.capture.accept_midi_gesture(now, None);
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
        let short_name = self.project().macro_control(index).map_or_else(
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

    /// Outside the Material Rack, step entry prefers the selected definition,
    /// then a launchable or song placement on the selected lane.
    fn midi_definition(&self, context: &workspace::MaterialContext<'_>) -> Result<Id> {
        let lane = self.selected_lane_object();
        self.selected_node()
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
    pub(super) fn record_midi_note(
        &mut self,
        midi: u8,
        velocity: Velocity,
        attack_lane: Option<Id>,
    ) -> Result<(Outcome, String)> {
        let mut context = self.material_context();
        let focused = self.pattern_canvas_focused();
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
                self.selected_node()
                    .context("Select a Material Rack stage")?,
                self.lenses().material_state().edit_scope,
            )
        } else {
            let node = self.midi_definition(&context)?;
            context = context.for_definition(node);
            (node, MaterialEditScope::SharedSource)
        };

        let length = context.length();
        let (index, pitch, live_step) = if self.playing() {
            let transport = self.transport_step();
            let song = self
                .song_position_opt(transport)
                .context("No active song step")?;
            if let Some(lane) = context.lane_id() {
                ensure!(
                    self.live().lane_state(lane).is_none(),
                    "The lane is playing a live override"
                );
            }
            let (index, pitch) =
                context.recording_note(song, self.live().live_values(), midi, attack_lane)?;
            let key = MidiRecordingStep::new(
                self.document().identity(),
                node,
                scope,
                index,
                transport,
                song,
            );
            (index, pitch, Some(key))
        } else {
            let index = self.cursor() % length;
            (index, context.pitch_for_midi_at(index, midi), None)
        };

        let mut events = if live_step.is_some() && self.midi().recorded_step() == live_step {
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
        let mut out = self.apply(Write::Step(edit))?;
        let label = if let Some(step) = live_step {
            let effective = self.selected_node().filter(|_| focused).unwrap_or(node);
            self.hardware
                .capture
                .record_midi_step(Some(step.on_node(effective)));
            format!("Rec step {} ← {}", index + 1, note_name(midi))
        } else {
            self.hardware.capture.record_midi_step(None);
            self.apply(crate::Cursor::Step((index + 1) % length));
            format!("Step {}/{length} ← {}", index + 1, note_name(midi))
        };
        self.set_status(label.clone());
        out.midi_feedback.push(MidiFeedback::Display {
            line1: "MIDI Record".into(),
            line2: label.clone(),
            value_bar: Some(velocity.to_midi_u7()),
        });
        Ok((out, label))
    }
}
