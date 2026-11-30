//! Step & 2D polyphonic voice edits at the cursor and repeat.
//!
//! Single point of truth for visual chord/sub-step voice sorting (`0` = lowest pitch .. `N-1` =
//! highest pitch), per-voice pitch/accidental/gate/velocity/probability/retrigger editing, chord
//! stacking (`o`), single-voice deletion (`x`), and whole-step clear (`X`).
use super::*;
use cadence_core::music::{
    note_name, Pitch, DEFAULT_GATE, DEFAULT_VELOCITY, MAX_CHORD_TONES, MAX_RETRIGGER,
};

/// Authoritative location of one voice inside a step's `Vec<NoteEvent>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepVoiceSlot {
    Event(usize),
    Chord { event: usize, tone: usize },
}

impl StepVoiceSlot {
    pub(crate) fn is_root(self) -> bool {
        matches!(self, Self::Event(0))
    }

    fn event_index(self) -> usize {
        match self {
            Self::Event(i) | Self::Chord { event: i, .. } => i,
        }
    }

    fn sort_key(self) -> (usize, usize) {
        match self {
            Self::Event(i) => (i, 0),
            Self::Chord { event, tone } => (event, tone + 1),
        }
    }
}

/// Visual pitch-ordered snapshot of one note voice inside a step's `Vec<NoteEvent>`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StepVoiceInfo {
    pub slot: StepVoiceSlot,
    pub pitch: Pitch,
    pub midi: u8,
    pub offset: f32,
    pub velocity: f32,
    pub gate: f32,
    pub probability: f32,
    pub retrigger: u8,
}

/// Return all sounding voices of `events` sorted visually from lowest pitch (`0`) to highest
/// (`N-1`) using `(root_midi, scale)` and a deterministic tie-breaker.
pub(crate) fn step_voices_sorted_in_key(
    root_midi: u8,
    scale: &[i8],
    events: &[NoteEvent],
) -> Vec<StepVoiceInfo> {
    let mut out = Vec::with_capacity(events.len() * 2);
    for (ev_idx, ev) in events.iter().enumerate() {
        out.push(StepVoiceInfo {
            slot: StepVoiceSlot::Event(ev_idx),
            pitch: ev.pitch,
            midi: ev.pitch.midi(root_midi, scale),
            offset: ev.offset,
            velocity: ev.velocity,
            gate: ev.gate,
            probability: ev.probability,
            retrigger: ev.retrigger,
        });
        for (tone_idx, tone) in ev.chord.iter().enumerate() {
            out.push(StepVoiceInfo {
                slot: StepVoiceSlot::Chord {
                    event: ev_idx,
                    tone: tone_idx,
                },
                pitch: tone.pitch,
                midi: tone.pitch.midi(root_midi, scale),
                offset: ev.offset,
                velocity: tone.velocity,
                gate: tone.gate,
                probability: ev.probability,
                retrigger: ev.retrigger,
            });
        }
    }
    out.sort_by_key(|v| {
        (
            v.midi,
            v.pitch,
            (v.offset * 10_000.0).round() as i32,
            v.slot.sort_key(),
        )
    });
    out
}

/// Return all sounding voices of `events` sorted visually from lowest pitch (`0`) to highest
/// (`N-1`) using the project's song key.
pub(crate) fn step_voices_sorted(project: &Project, events: &[NoteEvent]) -> Vec<StepVoiceInfo> {
    step_voices_sorted_in_key(project.root_midi, project.scale.as_slice(), events)
}

impl StepVoiceInfo {
    /// The voice's note name. A fixed note is written the way it is typed, `=C2`.
    pub(crate) fn name(&self) -> String {
        match self.pitch {
            Pitch::Degree { .. } => note_name(self.midi),
            Pitch::Midi(_) => format!("={}", note_name(self.midi)),
        }
    }
}

/// Canonical header/status readout for the focused voice on a step
/// (e.g., `Voice 2/4 · A♭4 · len 1.50 · vel 88%`).
pub(crate) fn format_voice_readout(voices: &[StepVoiceInfo], selected: usize) -> Option<String> {
    if voices.is_empty() {
        return None;
    }
    let idx = selected.min(voices.len() - 1);
    let v = voices[idx];
    let mut text = format!(
        "Voice {}/{} · {} · len {:.2} · vel {:.0}%",
        idx + 1,
        voices.len(),
        v.name(),
        v.gate,
        v.velocity * 100.0
    );
    if v.offset > 0.001 {
        text.push_str(&format!(" · +{:.2}s", v.offset));
    }
    if v.probability < 0.999 {
        text.push_str(&format!(" · prob {:.0}%", v.probability * 100.0));
    }
    if v.retrigger > 1 {
        text.push_str(&format!(" · ×{}", v.retrigger));
    }
    Some(text)
}

/// The pitch of the voice at `slot`, to change in place.
fn voice_pitch_mut(events: &mut [NoteEvent], slot: StepVoiceSlot) -> Option<&mut Pitch> {
    match slot {
        StepVoiceSlot::Event(i) => events.get_mut(i).map(|ev| &mut ev.pitch),
        StepVoiceSlot::Chord { event, tone } => events
            .get_mut(event)
            .and_then(|ev| ev.chord.get_mut(tone))
            .map(|c| &mut c.pitch),
    }
}

impl App {
    /// True when notes are being written for a kit, so note names and piano keys write fixed
    /// notes: the selected instrument answers each of its zones on a single key.
    pub(crate) fn writes_fixed_notes(&self) -> bool {
        self.selected_instrument
            .and_then(|id| self.instrument(id))
            .is_some_and(|instrument| instrument.rack.is_kit())
    }

    /// Resolve the musical key `(root_midi, scale)` active for the current editing scope,
    /// placement, or section via `project.key_for(song_step, owner)`.
    pub(crate) fn editing_key(&self) -> (u8, &[i8]) {
        let project = self.doc.project();
        if let EditScope::Placement(pid) = self.scope {
            if let Some(block) = self.block(pid) {
                if let Some(pl) = block.as_play() {
                    let song_step = (i64::from(pl.start_step) + self.cursor as i64).max(0) as u64;
                    let owner =
                        project.conductor_owner(song_step, pl.context, block.home.instance());
                    return project.key_for(song_step, owner);
                }
            }
        }
        if let Some(node_id) = self.selected_node {
            if let Some(pid) = self.selected_placement {
                if let Some(block) = self.block(pid) {
                    if let Some(pl) = block.as_play() {
                        if pl.node == node_id || project.derives_from(pl.node, node_id) {
                            let local = (self.cursor as i64)
                                .min(i64::from(pl.length_steps.saturating_sub(1)));
                            let song_step = (i64::from(pl.start_step) + local).max(0) as u64;
                            let owner = project.conductor_owner(
                                song_step,
                                pl.context,
                                block.home.instance(),
                            );
                            return project.key_for(song_step, owner);
                        }
                    }
                }
            }
            // If every placement referencing/deriving this node resolves to one common key
            // (for example, a motif used only inside a modulated Chorus), honor that key.
            let sheets = project.sheets();
            let mut common_key: Option<(u8, &[i8])> = None;
            let mut saw_any = false;
            for lane in &project.lanes {
                for played in sheets.lane(lane.id) {
                    let Some(pl) = played.as_play() else {
                        continue;
                    };
                    if pl.node != node_id && !project.derives_from(pl.node, node_id) {
                        continue;
                    }
                    let song_step = u64::from(played.from);
                    let owner = project.conductor_owner(song_step, pl.context, played.instance);
                    let key = project.key_for(song_step, owner);
                    saw_any = true;
                    match common_key {
                        None => common_key = Some(key),
                        Some(prev) if prev == key => {}
                        Some(_) => return (project.root_midi, project.scale.as_slice()),
                    }
                }
            }
            if saw_any {
                if let Some(key) = common_key {
                    return key;
                }
            }
        }
        (project.root_midi, project.scale.as_slice())
    }

    /// MIDI note corresponding to `pitch` in the active editing key.
    pub(crate) fn editing_midi_of(&self, pitch: Pitch) -> u8 {
        let (root_midi, scale) = self.editing_key();
        pitch.midi(root_midi, scale)
    }

    /// The pitch a note written on an empty step starts from: the kit's first pad when
    /// writing for a kit, the first scale degree otherwise.
    pub(crate) fn first_note_pitch(&self) -> Pitch {
        self.selected_instrument
            .and_then(|id| self.instrument(id))
            .filter(|instrument| instrument.rack.is_kit())
            .and_then(|instrument| instrument.rack.lowest_key())
            .map_or(Pitch::degree(1), Pitch::Midi)
    }

    /// The pitch that sounds `midi` for the instrument and active key being written for:
    /// a fixed note for a kit, the nearest scale degree in `editing_key()` otherwise.
    pub(crate) fn pitch_for_midi(&self, midi: u8) -> Pitch {
        if self.writes_fixed_notes() {
            Pitch::Midi(midi)
        } else {
            let (root_midi, scale) = self.editing_key();
            Pitch::from_midi_in_key(midi, root_midi, scale)
        }
    }

    /// The pitch to write into `node` so that `midi` is what sounds when the note plays
    /// at `song_step`: a fixed note for a kit; otherwise the degree of the key at that step,
    /// less the harmony and the voice transpose it will be heard through. Recording while the
    /// song plays uses this, so a take plays back as it was played.
    pub(crate) fn pitch_sounding_at(&self, midi: u8, song_step: u64, node: Id) -> Pitch {
        if self.writes_fixed_notes() {
            return Pitch::Midi(midi);
        }
        let project = self.doc.project();
        let sheets = project.sheets();
        let lane = self.selected_lane.and_then(|id| project.lane(id));
        let played = lane.and_then(|l| sheets.at(l.id, song_step));
        let active_pl = played
            .as_ref()
            .and_then(|p| p.as_play())
            .filter(|pl| pl.node == node || project.derives_from(pl.node, node));
        let root_node = active_pl.map_or(node, |pl| pl.node);
        let owner = match (active_pl, played.as_ref()) {
            (Some(pl), Some(played)) => {
                project.conductor_owner(song_step, pl.context, played.instance)
            }
            _ => None,
        };
        let ctx = project.context_for(
            song_step,
            owner,
            project.inheritance(root_node),
            self.live.live_values(),
        );
        let voice_transpose = i32::from(lane.and_then(|l| l.voice.transpose).unwrap_or(0))
            + i32::from(active_pl.and_then(|pl| pl.voice.transpose).unwrap_or(0));
        let written = i32::from(midi) - voice_transpose;
        Pitch::from_midi_in_key(written.clamp(0, 127) as u8, ctx.root_midi, ctx.scale)
            .shifted_degrees(-ctx.harmony)
    }

    /// The MIDI note and velocity of the voice at `slot`, for auditioning an edit.
    fn voice_sound(&self, events: &[NoteEvent], slot: StepVoiceSlot) -> (u8, f32) {
        match slot {
            StepVoiceSlot::Chord { event, tone } => events
                .get(event)
                .and_then(|ev| ev.chord.get(tone))
                .map(|c| (self.editing_midi_of(c.pitch), c.velocity))
                .unwrap_or((60, DEFAULT_VELOCITY)),
            StepVoiceSlot::Event(idx) => events
                .get(idx)
                .map(|ev| (self.editing_midi_of(ev.pitch), ev.velocity))
                .unwrap_or((60, DEFAULT_VELOCITY)),
        }
    }

    pub(super) fn edits_for_current_notes(&self, mut events: Vec<NoteEvent>) -> Result<Edit> {
        let step_u32 = u32::try_from(self.cursor).context("Step is out of range")?;
        for ev in &mut events {
            ev.step = step_u32;
        }
        match self.scope {
            EditScope::Definition => {
                let id = self.selected_node.context("Select a node")?;
                match self.node(id).map(|n| &n.body) {
                    Some(NodeBody::Notes { .. }) => Ok(Edit::SetNote {
                        node: id,
                        step: step_u32,
                        events,
                    }),
                    Some(NodeBody::Variation { .. }) => Ok(Edit::SetVariationStep {
                        node: id,
                        step: step_u32,
                        events: Some(events),
                    }),
                    _ => bail!(
                        "Derived material is a preview: open a source (Enter/gs), vary this node, open local occurrence (o from Placement), or freeze (F)"
                    ),
                }
            }
            EditScope::Placement(placement) => {
                // One-off placement exception; source conditions were already evaluated at its clock.
                for ev in &mut events {
                    ev.condition = StepCondition::ALWAYS;
                }
                Ok(Edit::SetException {
                    placement,
                    step: step_u32,
                    events: Some(events),
                })
            }
        }
    }

    pub(super) fn authored_notes_at(&self, mut node_id: Id, step: u32) -> Result<Vec<NoteEvent>> {
        let mut seen = Vec::new();
        while !seen.contains(&node_id) {
            seen.push(node_id);
            match self.node(node_id).map(|n| &n.body) {
                Some(NodeBody::Notes {
                    length_steps,
                    events,
                }) => {
                    let wrapped = step % (*length_steps).max(1);
                    return Ok(events
                        .iter()
                        .filter(|ev| ev.step == wrapped)
                        .cloned()
                        .collect());
                }
                Some(NodeBody::Variation { base, changes }) => {
                    let len = (self.node_period(node_id) as u32).max(1);
                    let wrapped = step % len;
                    if let Some(change) = changes.iter().find(|c| c.step == wrapped) {
                        return Ok(change.events.clone());
                    }
                    node_id = *base;
                }
                _ => {
                    return match self.value_of(
                        Some(node_id),
                        EditScope::Definition,
                        step as usize,
                    )? {
                        NodeValue::Notes(events) => Ok(events),
                        _ => bail!("Select note material"),
                    };
                }
            }
        }
        bail!("Cyclic variation chain")
    }

    pub(super) fn current_notes(&self) -> Result<Vec<NoteEvent>> {
        if let EditScope::Definition = self.scope {
            if let Some(id) = self.selected_node {
                if matches!(
                    self.node(id).map(|n| &n.body),
                    Some(NodeBody::Notes { .. } | NodeBody::Variation { .. })
                ) {
                    let step = u32::try_from(self.cursor).context("Step is out of range")?;
                    return self.authored_notes_at(id, step);
                }
            }
        }
        match self.current_value(self.cursor)? {
            NodeValue::Notes(events) => Ok(events),
            _ => bail!("Select note material"),
        }
    }

    pub(crate) fn can_edit_current_node_notes(&self) -> bool {
        let Some(id) = self.selected_node else {
            return false;
        };
        match self.scope {
            EditScope::Definition => self.node(id).is_some_and(|n| {
                matches!(n.body, NodeBody::Notes { .. } | NodeBody::Variation { .. })
            }),
            EditScope::Placement(_) => self
                .doc
                .project()
                .node_type(id)
                .is_ok_and(|nt| nt == NodeType::Notes),
        }
    }

    /// Sorted voices at the current Pattern step cursor (`0` = lowest .. `N-1` = highest).
    pub(crate) fn current_step_voices(&self) -> Vec<StepVoiceInfo> {
        let Ok(events) = self.current_notes() else {
            return Vec::new();
        };
        let (root_midi, scale) = self.editing_key();
        step_voices_sorted_in_key(root_midi, scale, &events)
    }

    /// Clamp `self.note_voice` cleanly to the voices present at `self.cursor`.
    pub(crate) fn clamp_note_voice(&mut self) {
        let count = self.current_step_voices().len();
        self.note_voice = self.note_voice.min(count.saturating_sub(1));
    }

    /// Move `self.note_voice` visually up (`delta > 0`) or down (`delta < 0`) through the chord stack.
    pub(crate) fn step_note_voice(&mut self, delta: isize, wrap: bool) {
        let voices = self.current_step_voices();
        if voices.is_empty() {
            self.note_voice = 0;
            self.status = format!("Step {} · empty", self.cursor + 1);
            return;
        }
        let cur = self.note_voice.min(voices.len() - 1) as isize;
        let next = if wrap {
            (cur + delta).rem_euclid(voices.len() as isize) as usize
        } else {
            (cur + delta).clamp(0, voices.len() as isize - 1) as usize
        };
        self.note_voice = next;
        if let Some(readout) = format_voice_readout(&voices, next) {
            self.status = format!("Step {} · {readout}", self.cursor + 1);
        }
    }

    /// Audition a single MIDI note through the selected instrument (or preview rack).
    pub(crate) fn attach_note_audition(&self, out: &mut Outcome, midi: u8, velocity: f32) {
        if let Some(id) = self.selected_instrument {
            out.audition_instrument = Some((id, midi, velocity));
        } else {
            out.rack_audition = Some((self.preview_patch.clone(), midi, velocity));
        }
    }

    fn selected_slot_in(&self, events: &[NoteEvent]) -> Option<StepVoiceSlot> {
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, events);
        if voices.is_empty() {
            return None;
        }
        let idx = self.note_voice.min(voices.len() - 1);
        Some(voices[idx].slot)
    }

    fn retrack_slot(&mut self, events: &[NoteEvent], slot: StepVoiceSlot) {
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, events);
        if let Some(pos) = voices.iter().position(|v| v.slot == slot) {
            self.note_voice = pos;
        } else {
            self.note_voice = self.note_voice.min(voices.len().saturating_sub(1));
        }
        if let Some(readout) = format_voice_readout(&voices, self.note_voice) {
            self.status = format!("Step {} · {readout}", self.cursor + 1);
        }
    }

    /// Delete ONLY the selected voice at `self.cursor` (`x`).
    /// If an event's root is deleted and chord tones remain, promotes the next chord tone cleanly.
    pub(crate) fn delete_selected_voice(&mut self) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.note_voice = 0;
            self.status = format!("Step {} is already empty", self.cursor + 1);
            return Ok(Outcome::default());
        }
        let Some(slot) = self.selected_slot_in(&events) else {
            return Ok(Outcome::default());
        };
        match slot {
            StepVoiceSlot::Chord { event, tone }
                if event < events.len() && tone < events[event].chord.len() =>
            {
                events[event].chord.remove(tone);
            }
            StepVoiceSlot::Event(idx) if idx < events.len() => {
                if !events[idx].chord.is_empty() {
                    let promoted = events[idx].chord.remove(0);
                    events[idx].pitch = promoted.pitch;
                    events[idx].velocity = promoted.velocity;
                    events[idx].gate = promoted.gate;
                } else {
                    events.remove(idx);
                }
            }
            _ => {}
        }
        let edit = self.edits_for_current_notes(events.clone())?;
        let out = self.apply(Action::Edit { edit })?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        self.note_voice = self.note_voice.min(voices.len().saturating_sub(1));
        self.status = format_voice_readout(&voices, self.note_voice).map_or_else(
            || format!("Step {} cleared", self.cursor + 1),
            |r| format!("Deleted voice · {r}"),
        );
        Ok(out)
    }

    /// Clear the entire current step (`X`): removes all note events on this step.
    pub(crate) fn clear_current_step(&mut self) -> Result<Outcome> {
        let _ = self.current_notes()?;
        let edit = self.edits_for_current_notes(Vec::new())?;
        let out = self.apply(Action::Edit { edit })?;
        self.note_voice = 0;
        self.status = format!("Cleared step {}", self.cursor + 1);
        Ok(out)
    }

    /// Add/stack a new chord voice on the current step (`o`) while staying in `Mode::Normal`.
    /// An empty step gets the first note of the instrument being written for. Otherwise the
    /// new voice sits above the highest one: two scale degrees up, or the next key for a
    /// fixed note.
    pub(crate) fn stack_chord_voice(&mut self) -> Result<Outcome> {
        ensure!(
            self.can_edit_current_node_notes(),
            "Open a literal note source or variation (Enter/gs) or local occurrence (o from Placement)"
        );
        let mut events = self.current_notes()?;
        let step_u32 = self.cursor as u32;
        let (target_slot, new_midi, new_vel) = if events.is_empty() {
            let ev = NoteEvent::note(step_u32, self.first_note_pitch())
                .with_velocity(DEFAULT_VELOCITY)
                .with_gate(DEFAULT_GATE);
            let midi = self.editing_midi_of(ev.pitch);
            let vel = ev.velocity;
            events.push(ev);
            (StepVoiceSlot::Event(0), midi, vel)
        } else {
            let (root_midi, scale) = self.editing_key();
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
                velocity: highest.velocity,
                gate: highest.gate,
            };
            events[owner_idx].chord.push(tone);
            let slot = StepVoiceSlot::Chord {
                event: owner_idx,
                tone: events[owner_idx].chord.len() - 1,
            };
            let midi = self.editing_midi_of(tone.pitch);
            (slot, midi, tone.velocity)
        };
        let edit = self.edits_for_current_notes(events.clone())?;
        let mut out = self.apply(Action::Edit { edit })?;
        self.attach_note_audition(&mut out, new_midi, new_vel);
        self.retrack_slot(&events, target_slot);
        Ok(out)
    }

    fn commit_step_coalesced(&mut self, events: Vec<NoteEvent>, coalesce: bool) -> Result<Outcome> {
        let edit = self.edits_for_current_notes(events)?;
        let node = self.selected_node.unwrap_or(0);
        let label = format!("Edited step {}", self.cursor + 1);
        self.commit_coalesced(
            vec![edit],
            label,
            document::CoalesceKey::NodeStep {
                node,
                scope: self.scope,
                step: self.cursor,
            },
            coalesce,
        )
    }

    /// Move ONLY the selected voice's pitch in `Mode::Edit` (`j`/`k`, octave with `J`/`K`): a scale
    /// degree or seven for a degree note, a semitone or an octave for a fixed note.
    pub(crate) fn edit_selected_voice_pitch(
        &mut self,
        direction: i16,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        let slot = if events.is_empty() {
            let pitch = self.first_note_pitch().nudged(direction, coarse);
            events.push(NoteEvent::note(self.cursor as u32, pitch));
            StepVoiceSlot::Event(0)
        } else {
            let Some(slot) = self.selected_slot_in(&events) else {
                return Ok(Outcome::default());
            };
            let pitch = voice_pitch_mut(&mut events, slot).context("Chord voice missing")?;
            *pitch = pitch.nudged(direction, coarse);
            slot
        };
        let (midi, vel) = self.voice_sound(&events, slot);
        let mut out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.attach_note_audition(&mut out, midi, vel);
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Move ONLY the selected voice a chromatic step (`[` / `]` / `#`): the accidental of a
    /// degree note, held to one flat or sharp, or a semitone for a fixed note.
    pub(crate) fn edit_selected_voice_accidental(&mut self, delta: i8) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        let slot = if events.is_empty() {
            let pitch = self.first_note_pitch().inflected(delta);
            events.push(NoteEvent::note(self.cursor as u32, pitch));
            StepVoiceSlot::Event(0)
        } else {
            let Some(slot) = self.selected_slot_in(&events) else {
                return Ok(Outcome::default());
            };
            let pitch = voice_pitch_mut(&mut events, slot).context("Chord voice missing")?;
            *pitch = pitch.inflected(delta);
            slot
        };
        let (midi, vel) = self.voice_sound(&events, slot);
        let edit = self.edits_for_current_notes(events.clone())?;
        let mut out = self.apply(Action::Edit { edit })?;
        self.attach_note_audition(&mut out, midi, vel);
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Cycle step trigger condition (`c` / `C`) on a literal Notes or Variation node step.
    pub(crate) fn cycle_step_condition(&mut self, delta: i8) -> Result<Outcome> {
        ensure!(
            self.scope == EditScope::Definition,
            "Step conditions apply to node definitions"
        );
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · press o or i to add a note first".into();
            return Ok(Outcome::default());
        }
        let slot = self
            .selected_slot_in(&events)
            .unwrap_or(StepVoiceSlot::Event(0));
        let idx = slot.event_index().min(events.len() - 1);
        events[idx].condition = events[idx].condition.cycle(delta);
        let cond_label = if events[idx].condition.is_always() {
            "Always (1:1)".to_string()
        } else {
            events[idx].condition.label()
        };
        let edit = self.edits_for_current_notes(events)?;
        let out = self.apply(Action::Edit { edit })?;
        self.status = format!("Step {} condition → {cond_label}", self.cursor + 1);
        Ok(out)
    }

    /// Adjust the focused note event's trigger probability (`0.0..=1.0`).
    pub(crate) fn edit_selected_voice_probability(
        &mut self,
        delta: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · press o or i to add a note first".into();
            return Ok(Outcome::default());
        }
        let slot = self
            .selected_slot_in(&events)
            .unwrap_or(StepVoiceSlot::Event(0));
        let idx = slot.event_index().min(events.len() - 1);
        events[idx].probability =
            (((events[idx].probability + delta) * 100.0).round() / 100.0).clamp(0.0, 1.0);
        let out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Adjust the focused note event's retrigger count (`1..=MAX_RETRIGGER`).
    pub(crate) fn edit_selected_voice_retrigger(&mut self, delta: i8) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · press o or i to add a note first".into();
            return Ok(Outcome::default());
        }
        let slot = self
            .selected_slot_in(&events)
            .unwrap_or(StepVoiceSlot::Event(0));
        let idx = slot.event_index().min(events.len() - 1);
        let next = (i16::from(events[idx].retrigger) + i16::from(delta))
            .clamp(1, i16::from(MAX_RETRIGGER)) as u8;
        events[idx].retrigger = next;
        let edit = self.edits_for_current_notes(events.clone())?;
        let out = self.apply(Action::Edit { edit })?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Re-inherit the focused step from the underlying node (`Backspace` in `EditScope::Placement`
    /// or on a `NodeBody::Variation` in `EditScope::Definition`).
    pub(crate) fn clear_placement_step_exception(&mut self) -> Result<Outcome> {
        if let EditScope::Placement(placement_id) = self.scope {
            let (_, place) = self.placement(placement_id).context("Placement missing")?;
            let step = self.cursor as u32;
            if !place.exceptions.iter().any(|e| e.step == step) {
                self.status = format!(
                    "Step {} already inherits from node definition · Esc returns",
                    self.cursor + 1
                );
                return Ok(Outcome::default());
            }
            let out = self.apply(Action::Edit {
                edit: Edit::SetException {
                    placement: placement_id,
                    step,
                    events: None,
                },
            })?;
            self.status = format!(
                "Re-inherited step {} from node definition · u restores",
                self.cursor + 1
            );
            return Ok(out);
        }
        if let Some(node_id) = self.selected_node {
            if let Some(Node {
                body: NodeBody::Variation { changes, .. },
                ..
            }) = self.node(node_id)
            {
                let step = self.cursor as u32;
                if !changes.iter().any(|c| c.step == step) {
                    self.status = format!("Step {} already follows base node", self.cursor + 1);
                    return Ok(Outcome::default());
                }
                let out = self.apply(Action::Edit {
                    edit: Edit::SetVariationStep {
                        node: node_id,
                        step,
                        events: None,
                    },
                })?;
                self.status = format!(
                    "Reverted variation step {} to base node · u restores",
                    self.cursor + 1
                );
                return Ok(out);
            }
        }
        Ok(Outcome::default())
    }

    /// Adjust ONLY the selected voice's gate length in `Mode::Edit` (`h`/`l` ±0.25, `H`/`L` ±1.0).
    pub(crate) fn edit_selected_voice_gate(
        &mut self,
        delta_steps: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · press o or i to add a note first".into();
            return Ok(Outcome::default());
        }
        let Some(slot) = self.selected_slot_in(&events) else {
            return Ok(Outcome::default());
        };
        match slot {
            StepVoiceSlot::Event(idx) => {
                let ev = events.get_mut(idx).context("Event missing")?;
                ev.gate = (((ev.gate + delta_steps) * 100.0).round() / 100.0)
                    .clamp(param_ops::MIN_STEP_GATE, param_ops::MAX_STEP_GATE);
            }
            StepVoiceSlot::Chord { event, tone } => {
                let c = events
                    .get_mut(event)
                    .and_then(|ev| ev.chord.get_mut(tone))
                    .context("Chord voice missing")?;
                c.gate = (((c.gate + delta_steps) * 100.0).round() / 100.0)
                    .clamp(param_ops::MIN_STEP_GATE, param_ops::MAX_STEP_GATE);
            }
        }
        let out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Adjust ONLY the selected voice's velocity in `Mode::Edit` (`,/.` ±5%, `</>` ±15%).
    pub(crate) fn edit_selected_voice_velocity(
        &mut self,
        delta: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · press o or i to add a note first".into();
            return Ok(Outcome::default());
        }
        let Some(slot) = self.selected_slot_in(&events) else {
            return Ok(Outcome::default());
        };
        match slot {
            StepVoiceSlot::Event(idx) => {
                let ev = events.get_mut(idx).context("Event missing")?;
                ev.velocity = (((ev.velocity + delta) * 100.0).round() / 100.0).clamp(0.05, 1.0);
            }
            StepVoiceSlot::Chord { event, tone } => {
                let c = events
                    .get_mut(event)
                    .and_then(|ev| ev.chord.get_mut(tone))
                    .context("Chord voice missing")?;
                c.velocity = (((c.velocity + delta) * 100.0).round() / 100.0).clamp(0.05, 1.0);
            }
        }
        let out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Move a node's primary transform or generator parameter (fine or coarse).
    /// Automatable `NodeParam`s route through `nudge_param` so driven score parameters ride live
    /// values and macro overrides report consistently; structural parameters (`TimeScale`, `Every`,
    /// `Euclidean`) nudge directly via `NodeBody::nudged`.
    pub(crate) fn nudge_node_parameter(
        &mut self,
        node: Id,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let Some(node_obj) = self.node(node).cloned() else {
            return Ok(Outcome::default());
        };
        if let Some(param) = node_obj.body.primary_node_param() {
            return self.nudge_param(
                ParamAddress::Node { node, param },
                direction,
                coarse,
                coalesce,
            );
        }
        let Some(body) = node_obj.body.nudged(i32::from(direction), coarse) else {
            return Ok(Outcome::default());
        };
        if body == node_obj.body {
            self.status = format!(
                "{} · {} is at its limit",
                node_obj.display_name(),
                body.summary()
            );
            return Ok(Outcome::default());
        }
        let label = format!("{} · {}", node_obj.display_name(), body.summary());
        self.commit_coalesced(
            vec![Edit::PutNode {
                node: Node { body, ..node_obj },
            }],
            label,
            document::CoalesceKey::NodeParameter(node),
            coalesce,
        )
    }

    /// Toggle rest/active state on the current step (`m` on Notes, or rhythm hit / clear value).
    pub(crate) fn toggle_material(&mut self) -> Result<Outcome> {
        let id = self.selected_node.context("Select material")?;
        match self.node(id).context("Node missing")?.body.clone() {
            NodeBody::Rhythm { steps } => {
                ensure!(!steps.is_empty(), "Rhythm node is empty");
                let idx = self.cursor % steps.len();
                self.apply(Action::Edit {
                    edit: Edit::SetRhythm {
                        node: id,
                        step: idx,
                        active: !steps[idx],
                    },
                })
            }
            NodeBody::Values { .. } => self.apply(Action::Edit {
                edit: Edit::SetValue {
                    node: id,
                    step: self.cursor as u32,
                    value: None,
                },
            }),
            _ => {
                let events = self.current_notes()?;
                let next = if events.is_empty() {
                    vec![NoteEvent::note(self.cursor as u32, self.first_note_pitch())]
                } else {
                    Vec::new()
                };
                let edit = self.edits_for_current_notes(next)?;
                let out = self.apply(Action::Edit { edit })?;
                self.clamp_note_voice();
                Ok(out)
            }
        }
    }

    pub(super) fn repeat_last(&mut self) -> Result<Outcome> {
        let edits = self.last_edit.clone().context("No edit to repeat")?;
        let Ok([single]) = <[Edit; 1]>::try_from(edits) else {
            bail!("Creation and compound transactions are not blindly repeated");
        };
        let edit = match single {
            Edit::SetNote { events, .. } => self.edits_for_current_notes(events)?,
            Edit::SetVariationStep { events, .. } => match events {
                Some(events) => self.edits_for_current_notes(events)?,
                None => {
                    let node = self.selected_node.context("Select a variation node")?;
                    Edit::SetVariationStep {
                        node,
                        step: self.cursor as u32,
                        events: None,
                    }
                }
            },
            Edit::SetException { events, .. } => {
                let EditScope::Placement(placement) = self.scope else {
                    bail!("Repeat this exception in placement scope")
                };
                let step = self.cursor as u32;
                let events = events.map(|mut evs| {
                    for ev in &mut evs {
                        ev.step = step;
                    }
                    evs
                });
                Edit::SetException {
                    placement,
                    step,
                    events,
                }
            }
            Edit::SetValue { value, .. } => Edit::SetValue {
                node: self.selected_node.context("Select values")?,
                step: self.cursor as u32,
                value,
            },
            Edit::SetRhythm { active, .. } => Edit::SetRhythm {
                node: self.selected_node.context("Select rhythm")?,
                step: self.cursor,
                active,
            },
            _ => bail!("This object edit has no safe retargeting rule"),
        };
        self.apply(Action::Edit { edit })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{ConductorSlots, Item, Key, Placement, Section, SectionInstance};
    use cadence_core::music::named_scale;
    use cadence_core::rack::RackTemplate;
    use std::path::PathBuf;

    #[test]
    fn editing_key_spells_typed_notes_in_section_key_instead_of_song_key() {
        let mut project = Project::empty();
        // Song key is C major (MIDI 60).
        project.root_midi = 60;
        project.scale = named_scale("major").unwrap();
        let ch_id = 99;
        let inst_id = 100;
        let lane_id = 101;
        let node_id = 102;
        let sec_id = 103;
        let pl_id = 104;
        let inst_sec_id = 105;
        project
            .mixer
            .channels
            .push(Channel::new(ch_id, ChannelKind::Audio, "Lead"));
        project.instruments.push(InstrumentInstance {
            id: inst_id,
            name: "Lead".into(),
            rack: RackPatch::from_template(RackTemplate::Synth),
            channel: ch_id,
        });
        project.nodes.push(Node {
            id: node_id,
            name: Some("ChorusLead".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        });
        project.lanes.push(Lane::new(lane_id, "Lead", inst_id));
        let g_major = named_scale("major").unwrap();
        let mut section = Section::new(sec_id, "Chorus", 16);
        section.conductor = ConductorSlots {
            key: Some(Key {
                root_midi: 67, // G4
                scale: g_major.clone(),
            }),
            ..ConductorSlots::default()
        };
        section.items.push(Item::Play {
            lane: lane_id,
            placement: Placement::new(pl_id, node_id, 0, 16),
        });
        project.sections.push(section);
        project
            .instances
            .push(SectionInstance::new(inst_sec_id, sec_id, 16));

        let mut app = App::new_in_memory(project, PathBuf::from("/tmp/alt-key.json")).unwrap();
        app.selected_lane = Some(lane_id);
        app.selected_instrument = Some(inst_id);
        app.selected_node = Some(node_id);
        app.selected_placement = Some(pl_id);
        app.arrange_ui.step = 16;

        // In Definition scope tied to the Chorus placement, editing_key resolves G major (67).
        assert_eq!(app.editing_key(), (67, g_major.as_slice()));
        // Typing G4 (MIDI 67) spells as degree 1 of G major (not degree 5 of C major).
        assert_eq!(app.pitch_for_midi(67), Pitch::degree(1));
        assert_eq!(app.editing_midi_of(Pitch::degree(1)), 67);

        // In Placement exception scope, typing 'b' (G at octave 4 = MIDI 67) writes a degree-1 exception.
        app.scope = EditScope::Placement(pl_id);
        app.cursor = 0;
        app.input.octave = 4;
        app.handle_insert(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE))
            .unwrap();
        let block = app.block(pl_id).unwrap();
        let pl = block.as_play().unwrap();
        let exc = pl
            .exceptions
            .iter()
            .find(|c| c.step == 0)
            .expect("exception written at step 0");
        assert_eq!(exc.events.len(), 1);
        assert_eq!(exc.events[0].pitch, Pitch::degree(1));
    }

    #[test]
    fn variation_step_edits_write_variation_overrides_with_probability_and_retrigger() {
        let mut project = Project::empty();
        let ch_id = 99;
        let inst_id = 100;
        let lane_id = 101;
        let base_id = 102;
        let var_id = 103;
        project
            .mixer
            .channels
            .push(Channel::new(ch_id, ChannelKind::Audio, "Lead"));
        project.instruments.push(InstrumentInstance {
            id: inst_id,
            name: "Lead".into(),
            rack: RackPatch::from_template(RackTemplate::Synth),
            channel: ch_id,
        });
        project.nodes.push(Node {
            id: base_id,
            name: Some("Base".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::note(0, Pitch::degree(1))],
            },
        });
        project.nodes.push(Node {
            id: var_id,
            name: Some("BaseVar".into()),
            body: NodeBody::Variation {
                base: base_id,
                changes: Vec::new(),
            },
        });
        project.lanes.push(Lane::new(lane_id, "Lead", inst_id));

        let mut app =
            App::new_in_memory(project, PathBuf::from("/tmp/variation-edit.json")).unwrap();
        app.selected_lane = Some(lane_id);
        app.selected_instrument = Some(inst_id);
        app.selected_node = Some(var_id);
        app.scope = EditScope::Definition;
        app.cursor = 0;

        app.edit_selected_voice_probability(-0.25, false).unwrap();
        app.edit_selected_voice_retrigger(2).unwrap();

        // Base node remains untouched.
        let base_ev = match &app.node(base_id).unwrap().body {
            NodeBody::Notes { events, .. } => &events[0],
            _ => panic!("expected Notes"),
        };
        assert!((base_ev.probability - 1.0).abs() < 1e-6);
        assert_eq!(base_ev.retrigger, 1);

        // Variation carries the sparse override at step 0.
        let var_ev = match &app.node(var_id).unwrap().body {
            NodeBody::Variation { changes, .. } => {
                &changes
                    .iter()
                    .find(|c| c.step == 0)
                    .expect("override at step 0")
                    .events[0]
            }
            _ => panic!("expected Variation"),
        };
        assert!((var_ev.probability - 0.75).abs() < 1e-6);
        assert_eq!(var_ev.retrigger, 3);
    }
}
