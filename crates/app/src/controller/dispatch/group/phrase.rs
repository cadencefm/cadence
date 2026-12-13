//! Phrase edits share the note planner's occurrence and history boundary.
use super::*;
use crate::phrase_bloom::*;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::music::{
    analyze_chord, format_tick_duration, key_prefers_flats, transform_midi_chord_plr, ChordTone,
    NeoRiemannianOp, StepCondition, DEFAULT_GATE, DEFAULT_VELOCITY, MAX_CHORD_TONES,
    TICKS_PER_STEP,
};

impl SelectionPlan<'_> {
    pub(super) fn phrase(&self, edit: PhraseEdit) -> Result<EditDecision> {
        match edit {
            PhraseEdit::Continue(index) => self.apply_compose_petal_by_index(index),
            PhraseEdit::Split(divisor) => self.apply_phrase_tuplet_split(divisor),
            PhraseEdit::Tie => self.apply_phrase_tie_merge(),
            PhraseEdit::Voicing(op) => self.apply_phrase_voicing_op(op),
            PhraseEdit::Triad(op) => self.apply_phrase_plr(op),
        }
    }
    fn collect_editable_phrase_events(&self) -> Result<(usize, Vec<NoteEvent>)> {
        ensure!(
            self.material.can_edit_current_node_notes(),
            "Open a note source, variation or local placement"
        );
        let period = self.material.length().max(1);
        let mut all = Vec::new();
        for step in 0..period {
            let mut events = self.material.notes_at(step)?;
            for ev in &mut events {
                ev.step = step as u32;
                if matches!(self.workspace.pattern_scope(), EditScope::Placement(_)) {
                    ev.condition = StepCondition::ALWAYS;
                }
            }
            all.extend(events);
        }
        all.sort_by_key(|ev| (event_start_tick(ev), event_dur_ticks(ev)));
        Ok((period, all))
    }

    fn write_phrase(
        &self,
        before: &[NoteEvent],
        after: Vec<NoteEvent>,
        label: String,
        tick: u32,
        hear: Option<(u8, f32)>,
    ) -> Result<EditDecision> {
        let mut steps = BTreeMap::<usize, (Vec<&NoteEvent>, Vec<NoteEvent>)>::new();
        for event in before {
            steps.entry(event.step as usize).or_default().0.push(event);
        }
        for event in after {
            steps.entry(event.step as usize).or_default().1.push(event);
        }
        let mut edits = Vec::new();
        for (step, (old, new)) in steps {
            if !old.into_iter().eq(&new) {
                edits.push(self.material.edits_for_notes_at_step(step, new)?);
            }
        }
        let focus = EditFocus::Phrase {
            tick,
            midi: hear.map(|(pitch, _)| pitch),
        };
        if edits.is_empty() {
            return Ok(EditDecision::Focus(focus, label));
        }
        let edit = SongEdit::new(edits, label).material().focus(focus);
        Ok(match hear {
            Some((midi, velocity)) => {
                EditDecision::WriteAndHear(edit, AuditionRequest::EditedNote { midi, velocity })
            }
            None => EditDecision::Write(edit),
        })
    }

    /// Build a polyphonic [`NoteEvent`] at `(step, offset)` from sorted MIDI pitches (`pitches[0]`
    /// as root `pitch` and `pitches[1..]` as `ChordTone`s).
    fn build_note_event_from_midis(
        &self,
        step: u32,
        offset: f32,
        pitches: &[u8],
        velocity: f32,
        gate: f32,
    ) -> Result<NoteEvent> {
        let primary_midi = pitches.first().copied().unwrap_or(60);
        let velocity = Velocity::clamped(velocity.max(0.05));
        let gate = NoteGate::clamped(gate);
        let chord = pitches
            .iter()
            .skip(1)
            .take(MAX_CHORD_TONES)
            .map(|&m| ChordTone {
                pitch: self.material.pitch_for_midi_at(step as usize, m),
                velocity,
                gate,
            })
            .collect();
        NoteEvent::note(
            step,
            self.material.pitch_for_midi_at(step as usize, primary_midi),
        )
        .with_velocity(velocity)
        .with_gate(gate)
        .with_offset(offset)?
        .with_chord(chord)
    }

    fn apply_compose_petal_by_index(&self, idx: usize) -> Result<EditDecision> {
        let Some(spec) = COMPOSE_PETAL_SPECS.get(idx).copied() else {
            return Ok(EditDecision::Unchanged);
        };
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.workspace.current_compose_cursor_tick(period) % total_ticks;
        let anchor_idx = find_focused_event_index(&events, cursor_tick);
        let (root_midi, scale) = self
            .material
            .key_at(self.workspace.pattern_state().position.step());
        let kit_keys = self.material.active_kit_zone_keys();

        let fallback_midi = self
            .workspace
            .bloom()
            .anchor_pitch(root_midi, kit_keys.as_deref());

        let (write_start, anchor_pitches, anchor_vel) = if let Some(idx) = anchor_idx {
            let ev = &events[idx];
            let st = event_start_tick(ev);
            let same_step_count = events.iter().filter(|e| e.step == ev.step).count();
            // Default 16th-note steps (`offset == 0, gate == 0.75`) occupy one full 16th-note slot (240t)
            // when chaining forward so `u` from step 0 writes cleanly onto step 1.
            let slot_advance = if same_step_count == 1
                && st.is_multiple_of(TICKS_PER_STEP)
                && (ev.gate.as_f32() - DEFAULT_GATE).abs() < 0.02
            {
                TICKS_PER_STEP
            } else {
                event_dur_ticks(ev)
            };
            let next_tick = st.saturating_add(slot_advance) % total_ticks;
            let mut p = expand_note_event_midi_pitches(ev, root_midi, scale);
            if p.is_empty() {
                p.push(fallback_midi);
            }
            (next_tick, p, ev.velocity.as_f32())
        } else {
            (cursor_tick, vec![fallback_midi], DEFAULT_VELOCITY)
        };

        let dur = self.workspace.bloom().effective_dur_ticks().clamp(
            MIN_PHRASE_DUR_TICKS,
            total_ticks
                .saturating_sub(write_start)
                .max(MIN_PHRASE_DUR_TICKS),
        );
        let dur_lbl = format_tick_duration(dur);

        let Some(degree_delta) = spec.degree_delta else {
            let rest_end = write_start.saturating_add(dur);
            let mut updated = carve_event_window(&events, write_start, rest_end);
            updated.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));
            let next_tick = rest_end % total_ticks;
            return self.write_phrase(
                &events,
                updated,
                format!("Compose Rest ({dur_lbl})"),
                next_tick,
                None,
            );
        };

        let prefers_flats = key_prefers_flats(root_midi, scale);
        let stepped = step_voicing_pitches(
            &anchor_pitches,
            degree_delta,
            root_midi,
            scale,
            kit_keys.as_deref(),
        );
        let primary_midi = stepped.first().copied().unwrap_or(fallback_midi);
        let preview = format_pitches_preview_in_key(&stepped, prefers_flats);
        let (write_step, write_offset) = tick_to_step_offset(write_start, period);
        let new_gate = ticks_to_gate(dur);
        let new_ev = self.build_note_event_from_midis(
            write_step,
            write_offset,
            &stepped,
            anchor_vel,
            new_gate,
        )?;

        let mut updated = carve_event_window(&events, write_start, write_start.saturating_add(dur));
        updated.push(new_ev);
        updated.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));

        self.write_phrase(
            &events,
            updated,
            format!("Compose {} → {preview} ({dur_lbl})", spec.label),
            write_start,
            Some((primary_midi, anchor_vel)),
        )
    }

    /// Subdivide the focused note/chord span into `divisor` (`2..=5`) equal rational sub-spans,
    /// stepping single-note pitches diatonically in scale (or repeating chord voicings).
    fn apply_phrase_tuplet_split(&self, divisor: u8) -> Result<EditDecision> {
        if !(2..=5).contains(&divisor) {
            return Ok(EditDecision::Unchanged);
        }
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.workspace.current_compose_cursor_tick(period) % total_ticks;
        let Some(idx) = find_focused_event_index(&events, cursor_tick) else {
            return Ok(EditDecision::Notice(
                "No note at cursor to split into tuplet".into(),
            ));
        };

        let target = events[idx].clone();
        let target_start = event_start_tick(&target);
        let raw_dur = event_dur_ticks(&target);
        let same_step_count = events.iter().filter(|e| e.step == target.step).count();
        let span_ticks = if same_step_count == 1
            && target_start.is_multiple_of(TICKS_PER_STEP)
            && raw_dur <= TICKS_PER_STEP
        {
            TICKS_PER_STEP
        } else {
            raw_dur
        };
        let n = u32::from(divisor);
        if span_ticks < MIN_PHRASE_DUR_TICKS.saturating_mul(n) {
            return Ok(EditDecision::Notice(format!(
                "Span too short ({span_ticks}t) to split into ÷{divisor}"
            )));
        }

        let (root_midi, scale) = self
            .material
            .key_at(self.workspace.pattern_state().position.step());
        let kit_keys = self.material.active_kit_zone_keys();
        let orig_pitches = expand_note_event_midi_pitches(&target, root_midi, scale);
        let is_chord = orig_pitches.len() >= 2;
        let melodic_contour: &[i16] = match divisor {
            2 => &[0, 1],
            3 => &[0, 1, 2],
            4 => &[0, 1, 2, 1],
            _ => &[0, 1, 2, 3, 2],
        };

        let base_dur = span_ticks / n;
        let mut updated = events.clone();
        updated.remove(idx);
        updated = carve_event_window(
            &updated,
            target_start,
            target_start.saturating_add(span_ticks),
        );

        for k in 0..divisor {
            let ku = u32::from(k);
            let sub_start = target_start.saturating_add(ku * base_dur);
            if sub_start >= total_ticks {
                break;
            }
            let sub_dur = if k + 1 == divisor {
                target_start
                    .saturating_add(span_ticks)
                    .saturating_sub(sub_start)
            } else {
                base_dur
            }
            .max(MIN_PHRASE_DUR_TICKS);

            let sub_pitches = if is_chord {
                orig_pitches.clone()
            } else {
                let base_m = orig_pitches.first().copied().unwrap_or(root_midi);
                let deg_step = melodic_contour.get(usize::from(k)).copied().unwrap_or(0);
                step_voicing_pitches(&[base_m], deg_step, root_midi, scale, kit_keys.as_deref())
            };

            let (sub_step, sub_offset) = tick_to_step_offset(sub_start, period);
            let mut sub_ev = self.build_note_event_from_midis(
                sub_step,
                sub_offset,
                &sub_pitches,
                target.velocity.as_f32(),
                ticks_to_gate(sub_dur),
            )?;
            sub_ev.set_probability(target.probability())?;
            sub_ev.condition = target.condition;
            updated.push(sub_ev);
        }

        updated.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));
        self.write_phrase(
            &events,
            updated,
            format!("Split span into ÷{divisor} tuplet"),
            target_start,
            orig_pitches
                .first()
                .map(|&pitch| (pitch, target.velocity.as_f32())),
        )
    }

    /// True span-merging tie (`=`): absorbs the next subsequent note event's duration into the
    /// focused note event (`gate = next_end - cur_start`) as a single atomic Undo action.
    fn apply_phrase_tie_merge(&self) -> Result<EditDecision> {
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.workspace.current_compose_cursor_tick(period) % total_ticks;
        let Some(idx) = find_focused_event_index(&events, cursor_tick) else {
            return Ok(EditDecision::Notice("No note at cursor to tie".into()));
        };
        if idx + 1 >= events.len() {
            return Ok(EditDecision::Notice(
                "At end of phrase — nothing right to tie".into(),
            ));
        }

        let mut updated = events.clone();
        let next = updated.remove(idx + 1);
        let cur = &mut updated[idx];
        let cur_start = event_start_tick(cur);
        let next_end = event_start_tick(&next).saturating_add(event_dur_ticks(&next));
        let merged_ticks = next_end
            .saturating_sub(cur_start)
            .clamp(MIN_PHRASE_DUR_TICKS, total_ticks);
        let merged_gate = ticks_to_gate(merged_ticks);
        let gate = NoteGate::new(merged_gate)?;
        cur.gate = gate;
        for tone in cur.chord_tones_mut() {
            tone.gate = gate;
        }
        let cur_step = cur.step as usize;

        self.write_phrase(
            &events,
            updated,
            format!(
                "Tied note at step {} → len {:.2}",
                cur_step + 1,
                merged_gate
            ),
            cur_start,
            None,
        )
    }

    fn choose_voicing(
        events: &[NoteEvent],
        cursor_tick: u32,
        root_midi: u8,
        scale: &[i8],
    ) -> PhraseVoicingOp {
        if let Some(idx) = find_focused_event_index(events, cursor_tick) {
            let cur_pitches = expand_note_event_midi_pitches(&events[idx], root_midi, scale);
            match cur_pitches.len() {
                0 | 1 => PhraseVoicingOp::Triad,
                2 | 3 => PhraseVoicingOp::Seventh,
                4 => PhraseVoicingOp::Ninth,
                _ => {
                    let inverted =
                        analyze_chord(&cur_pitches).is_some_and(|ca| ca.bass_pc.is_some());
                    if inverted {
                        PhraseVoicingOp::Single
                    } else {
                        PhraseVoicingOp::InvertUp
                    }
                }
            }
        } else {
            PhraseVoicingOp::Triad
        }
    }

    /// Apply an explicit [`PhraseVoicingOp`] to the focused note event (or create one at cursor).
    fn apply_phrase_voicing_op(&self, op: Option<PhraseVoicingOp>) -> Result<EditDecision> {
        let (period, mut events) = self.collect_editable_phrase_events()?;
        let before = events.clone();
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.workspace.current_compose_cursor_tick(period) % total_ticks;
        let (key_root, scale) = self
            .material
            .key_at(self.workspace.pattern_state().position.step());
        let op = op.unwrap_or_else(|| Self::choose_voicing(&events, cursor_tick, key_root, scale));
        let fallback_midi = self.workspace.bloom().anchor_pitch(key_root, None);
        let (voiced_pitches, vel) = if let Some(idx) =
            find_focused_event_index(&events, cursor_tick)
        {
            let cur_pitches = expand_note_event_midi_pitches(&events[idx], key_root, scale);
            let root_midi = resolve_voicing_root_midi(&cur_pitches, fallback_midi);
            let next_pitches = build_voiced_pitches(&cur_pitches, root_midi, key_root, scale, op);
            let vel = events[idx].velocity.as_f32();
            let gate = events[idx].gate.as_f32();
            let mut replacement = self.build_note_event_from_midis(
                events[idx].step,
                events[idx].offset(),
                &next_pitches,
                vel,
                gate,
            )?;
            replacement.condition = events[idx].condition;
            replacement.set_probability(events[idx].probability())?;
            replacement.set_retrigger(events[idx].retrigger())?;
            events[idx] = replacement;
            (next_pitches, vel)
        } else {
            let next_pitches =
                build_voiced_pitches(&[fallback_midi], fallback_midi, key_root, scale, op);
            let (step, offset) = tick_to_step_offset(cursor_tick, period);
            let gate = ticks_to_gate(self.workspace.bloom().effective_dur_ticks());
            let new_ev = self.build_note_event_from_midis(
                step,
                offset,
                &next_pitches,
                DEFAULT_VELOCITY,
                gate,
            )?;
            events.push(new_ev);
            events.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));
            (next_pitches, DEFAULT_VELOCITY)
        };

        let preview =
            format_pitches_preview_in_key(&voiced_pitches, key_prefers_flats(key_root, scale));
        self.write_phrase(
            &before,
            events,
            format!("Voicing {} → {preview}", op.label()),
            cursor_tick,
            voiced_pitches.first().map(|&pitch| (pitch, vel)),
        )
    }

    /// Apply a Neo-Riemannian `P`/`L`/`R` transformation across 1-note, 3-note, and 4+ note chords.
    fn apply_phrase_plr(&self, op: NeoRiemannianOp) -> Result<EditDecision> {
        let (period, mut events) = self.collect_editable_phrase_events()?;
        let before = events.clone();
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.workspace.current_compose_cursor_tick(period) % total_ticks;
        let Some(idx) = find_focused_event_index(&events, cursor_tick) else {
            return Ok(EditDecision::Notice(format!(
                "No note or chord at cursor for Tonnetz {}",
                op.short_label()
            )));
        };

        let (key_root, scale) = self
            .material
            .key_at(self.workspace.pattern_state().position.step());
        let prefers_flats = key_prefers_flats(key_root, scale);
        let cur_pitches = expand_note_event_midi_pitches(&events[idx], key_root, scale);
        let before_lbl = format_pitches_preview_in_key(&cur_pitches, prefers_flats);
        let Some(transformed) = transform_midi_chord_plr(&cur_pitches, op) else {
            return Ok(EditDecision::Notice(
                "This pitch set cannot take a triad transformation".into(),
            ));
        };
        let after_lbl = format_pitches_preview_in_key(&transformed, prefers_flats);
        let vel = events[idx].velocity.as_f32();
        let gate = events[idx].gate.as_f32();
        let mut replacement = self.build_note_event_from_midis(
            events[idx].step,
            events[idx].offset(),
            &transformed,
            vel,
            gate,
        )?;
        replacement.condition = events[idx].condition;
        replacement.set_probability(events[idx].probability())?;
        replacement.set_retrigger(events[idx].retrigger())?;
        events[idx] = replacement;

        self.write_phrase(
            &before,
            events,
            format!("Tonnetz {} · {before_lbl} → {after_lbl}", op.short_label()),
            cursor_tick,
            transformed.first().map(|&pitch| (pitch, vel)),
        )
    }
}
