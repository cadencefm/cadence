//! Step & 2D polyphonic voice edits at the cursor and repeat.
//!
//! Single point of truth for visual chord/sub-step voice sorting (`0` = lowest pitch .. `N-1` =
//! highest pitch), per-voice pitch/accidental/gate/velocity/probability/retrigger editing, chord
//! stacking (`o`), single-voice deletion (`x`), and whole-step clear (`X`).
use super::*;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::music::{
    Pitch, StepCondition, DEFAULT_GATE, DEFAULT_VELOCITY, MAX_CHORD_TONES, MAX_RETRIGGER,
};

/// Musical sub-step snap positions inside a single 16th-note step (`0`, 16th-quarters, triplets).
pub(crate) const SUB_STEP_GRID: [f32; 6] = [0.0, 0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75];

/// Upper clamp for interactive sub-step nudging (`NoteEvent::validate` requires `< 1.0`).
pub(crate) const MAX_SUB_STEP_OFFSET: f32 = 0.95;

/// Parse an exact sub-step offset from decimal (`0`, `0.25`, `.5`) or musical fraction (`1/3`, `2/3`, `3/4`).
pub(crate) fn parse_sub_step_offset(raw: &str) -> Result<f32> {
    let trimmed = raw
        .trim()
        .trim_start_matches('+')
        .trim_end_matches('s')
        .trim();
    ensure!(
        !trimmed.is_empty(),
        "Enter an offset in 0..1 (e.g. 0, 0.5, 1/3, 2/3, 3/4)"
    );
    let value = if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num: f32 = num_s.trim().parse().context("Invalid fraction numerator")?;
        let den: f32 = den_s
            .trim()
            .parse()
            .context("Invalid fraction denominator")?;
        ensure!(
            den > 0.0 && den.is_finite(),
            "Fraction denominator must be positive"
        );
        num / den
    } else {
        trimmed
            .parse::<f32>()
            .context("Enter decimal (0..0.99) or fraction (e.g. 1/2, 1/3, 2/3, 3/4)")?
    };
    ensure!(
        value.is_finite() && (0.0..=0.99).contains(&value),
        "Sub-step offset must be within 0.00..=0.99 (e.g. 0, 1/4, 1/3, 1/2, 2/3, 3/4)"
    );
    Ok((value * 10_000.0).round() / 10_000.0)
}

/// Format a sub-step offset compactly, recognizing common fractions (`1/4`, `1/3`, `1/2`, `2/3`, `3/4`).
pub(crate) fn format_sub_step_offset(offset: f32) -> String {
    let clamped = offset.clamp(0.0, 0.9999);
    const NAMED: &[(f32, &str)] = &[
        (0.0, "0 (on grid)"),
        (0.25, "+1/4 (0.25)"),
        (1.0 / 3.0, "+1/3 (0.33)"),
        (0.5, "+1/2 (0.50)"),
        (2.0 / 3.0, "+2/3 (0.67)"),
        (0.75, "+3/4 (0.75)"),
    ];
    for &(pos, label) in NAMED {
        if (clamped - pos).abs() < 0.005 {
            return label.into();
        }
    }
    format!("+{clamped:.2}s")
}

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
    pub properties: VoiceProperties,
}

/// Musical attributes that must travel with a note when its step or pitch changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VoiceProperties {
    pub offset: f32,
    pub velocity: Velocity,
    pub gate: NoteGate,
    pub condition: StepCondition,
    pub probability: f32,
    pub retrigger: u8,
}

impl VoiceProperties {
    fn shares_trigger(self, event: &NoteEvent) -> bool {
        self.offset == event.offset
            && self.condition == event.condition
            && self.probability == event.probability
            && self.retrigger == event.retrigger
    }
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
        let properties = VoiceProperties {
            offset: ev.offset,
            velocity: ev.velocity,
            gate: ev.gate,
            condition: ev.condition,
            probability: ev.probability,
            retrigger: ev.retrigger,
        };
        out.push(StepVoiceInfo {
            slot: StepVoiceSlot::Event(ev_idx),
            pitch: ev.pitch,
            midi: ev.pitch.midi(root_midi, scale),
            properties,
        });
        for (tone_idx, tone) in ev.chord.iter().enumerate() {
            out.push(StepVoiceInfo {
                slot: StepVoiceSlot::Chord {
                    event: ev_idx,
                    tone: tone_idx,
                },
                pitch: tone.pitch,
                midi: tone.pitch.midi(root_midi, scale),
                properties: VoiceProperties {
                    velocity: tone.velocity,
                    gate: tone.gate,
                    ..properties
                },
            });
        }
    }
    out.sort_by_key(|v| {
        (
            v.midi,
            v.pitch,
            (v.properties.offset * 10_000.0).round() as i32,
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
    /// The voice's note name spelled for the active key signature (`prefers_flats`).
    /// A fixed MIDI note is prefixed with `=`, matching typed notation (`=C2`).
    pub(crate) fn name_in_key(&self, prefers_flats: bool) -> String {
        match self.pitch {
            Pitch::Degree { .. } => cadence_core::music::note_name_in_key(self.midi, prefers_flats),
            Pitch::Midi(_) => {
                format!(
                    "={}",
                    cadence_core::music::note_name_in_key(self.midi, prefers_flats)
                )
            }
        }
    }
}

/// Canonical header/status readout for the focused voice on a step
/// (e.g., `Voice 2/4 · Ab4 · len 1.50 · vel 88%`), spelled using `prefers_flats`.
pub(crate) fn format_voice_readout(
    voices: &[StepVoiceInfo],
    selected: usize,
    prefers_flats: bool,
) -> Option<String> {
    if voices.is_empty() {
        return None;
    }
    let idx = selected.min(voices.len() - 1);
    let v = voices[idx];
    let mut text = format!(
        "Voice {}/{} · {} · len {:.2} · vel {}",
        idx + 1,
        voices.len(),
        v.name_in_key(prefers_flats),
        v.properties.gate.as_f32(),
        v.properties.velocity
    );
    if v.properties.offset > 0.001 {
        text.push_str(&format!(" · +{:.2}s", v.properties.offset));
    }
    if v.properties.probability < 0.999 {
        text.push_str(&format!(" · prob {:.0}%", v.properties.probability * 100.0));
    }
    if v.properties.retrigger > 1 {
        text.push_str(&format!(" · ×{}", v.properties.retrigger));
    }
    Some(text)
}

/// Remove the single voice at `slot` from `events`, promoting the first chord tone if the root is removed.
pub(crate) fn remove_voice_slot(events: &mut Vec<NoteEvent>, slot: StepVoiceSlot) {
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
}

/// Remove every voice whose resolved MIDI pitch is in `midis`, returning the removed voices
/// in ascending pitch order while leaving unselected chord tones on the step intact.
pub(crate) fn remove_midis_from_step_events(
    root_midi: u8,
    scale: &[i8],
    events: &mut Vec<NoteEvent>,
    midis: &std::collections::BTreeSet<u8>,
) -> Vec<StepVoiceInfo> {
    let mut removed = Vec::new();
    loop {
        let voices = step_voices_sorted_in_key(root_midi, scale, events);
        let Some(&found) = voices.iter().find(|v| midis.contains(&v.midi)) else {
            break;
        };
        removed.push(found);
        remove_voice_slot(events, found.slot);
    }
    removed
}

pub(crate) fn event_contains_midi(event: &NoteEvent, root: u8, scale: &[i8], midi: u8) -> bool {
    event.pitch.midi(root, scale) == midi
        || event
            .chord
            .iter()
            .any(|tone| tone.pitch.midi(root, scale) == midi)
}

/// Insert one note voice onto `dst_step`'s `events` (merging as a chord tone onto a matching
/// sub-step event when possible, or appending a new `NoteEvent`), skipping duplicate pitches.
/// Returns the resolved destination MIDI key for selection.
pub(crate) fn insert_voice_into_step_events(
    root_midi: u8,
    scale: &[i8],
    events: &mut Vec<NoteEvent>,
    dst_step: usize,
    pitch: Pitch,
    properties: VoiceProperties,
) -> u8 {
    let VoiceProperties {
        offset,
        velocity,
        gate,
        condition,
        probability,
        retrigger,
    } = properties;
    let midi = pitch.midi(root_midi, scale);
    // Only voices with the same trigger can share an event. When a chord is full, a new
    // event retains the voice without displacing the destination's existing tones.
    let mut available = None;
    for event in events
        .iter_mut()
        .filter(|event| properties.shares_trigger(event))
    {
        if event_contains_midi(event, root_midi, scale, midi) {
            return midi;
        }
        if event.chord.len() < MAX_CHORD_TONES && available.is_none() {
            available = Some(event);
        }
    }
    if let Some(event) = available {
        event.chord.push(ChordTone {
            pitch,
            velocity,
            gate,
        });
    } else {
        events.push(
            NoteEvent::note(dst_step as u32, pitch)
                .with_offset(offset)
                .with_velocity(velocity)
                .with_gate(gate)
                .with_condition(condition)
                .with_probability(probability)
                .with_retrigger(retrigger),
        );
    }
    midi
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

fn slot_gate(events: &[NoteEvent], slot: StepVoiceSlot) -> Result<f32> {
    match slot {
        StepVoiceSlot::Event(idx) => Ok(events.get(idx).context("Event missing")?.gate.as_f32()),
        StepVoiceSlot::Chord { event, tone } => Ok(events
            .get(event)
            .and_then(|ev| ev.chord.get(tone))
            .context("Chord voice missing")?
            .gate
            .as_f32()),
    }
}

fn write_slot_gate(events: &mut [NoteEvent], slot: StepVoiceSlot, raw_gate: f32) -> Result<()> {
    assign_gate(
        events,
        slot,
        NoteGate::clamped((raw_gate * 100.0).round() / 100.0),
    )
}

fn assign_gate(events: &mut [NoteEvent], slot: StepVoiceSlot, clamped: NoteGate) -> Result<()> {
    match slot {
        StepVoiceSlot::Event(idx) => {
            events.get_mut(idx).context("Event missing")?.gate = clamped;
        }
        StepVoiceSlot::Chord { event, tone } => {
            events
                .get_mut(event)
                .and_then(|ev| ev.chord.get_mut(tone))
                .context("Chord voice missing")?
                .gate = clamped;
        }
    }
    Ok(())
}

fn slot_velocity(events: &[NoteEvent], slot: StepVoiceSlot) -> Result<f32> {
    match slot {
        StepVoiceSlot::Event(idx) => {
            Ok(events.get(idx).context("Event missing")?.velocity.as_f32())
        }
        StepVoiceSlot::Chord { event, tone } => Ok(events
            .get(event)
            .and_then(|ev| ev.chord.get(tone))
            .context("Chord voice missing")?
            .velocity
            .as_f32()),
    }
}

fn write_slot_velocity(
    events: &mut [NoteEvent],
    slot: StepVoiceSlot,
    raw_velocity: f32,
) -> Result<()> {
    assign_velocity(
        events,
        slot,
        Velocity::clamped((raw_velocity * 100.0).round() / 100.0),
    )
}

fn assign_velocity(events: &mut [NoteEvent], slot: StepVoiceSlot, clamped: Velocity) -> Result<()> {
    match slot {
        StepVoiceSlot::Event(idx) => {
            events.get_mut(idx).context("Event missing")?.velocity = clamped;
        }
        StepVoiceSlot::Chord { event, tone } => {
            events
                .get_mut(event)
                .and_then(|ev| ev.chord.get_mut(tone))
                .context("Chord voice missing")?
                .velocity = clamped;
        }
    }
    Ok(())
}

/// Absolute target for the voice under the pointer. All participating voices
/// receive one shared delta, bounded by the shortest and longest values.
#[derive(Clone, Copy)]
pub(crate) enum VoiceAdjustment {
    Gate(f32),
    Velocity(f32),
}

impl VoiceAdjustment {
    fn value(self, properties: VoiceProperties) -> f32 {
        match self {
            Self::Gate(_) => properties.gate.as_f32(),
            Self::Velocity(_) => properties.velocity.as_f32(),
        }
    }
    fn bounds(self) -> (f32, f32) {
        match self {
            Self::Gate(_) => cadence_core::params::NodeParam::NotesGate.bounds(),
            Self::Velocity(_) => cadence_core::params::NodeParam::NotesVel.bounds(),
        }
    }
    fn delta(self, anchor: VoiceProperties) -> Result<f32> {
        let (Self::Gate(requested) | Self::Velocity(requested)) = self;
        ensure!(requested.is_finite(), "Note adjustment must be finite");
        Ok((requested * 100.0).round() / 100.0 - self.value(anchor))
    }
    fn apply(self, events: &mut [NoteEvent], voice: StepVoiceInfo, delta: f32) -> Result<()> {
        let value = self.value(voice.properties) + delta;
        match self {
            Self::Gate(_) => assign_gate(events, voice.slot, NoteGate::clamped(value)),
            Self::Velocity(_) => assign_velocity(events, voice.slot, Velocity::clamped(value)),
        }
    }
}

impl App {
    /// True when notes are being written for a kit, so note names and piano keys write fixed
    /// notes: the selected Voice Rack answers each of its zones on a single key.
    pub(crate) fn writes_fixed_notes(&self) -> bool {
        self.selected_voice_rack_id()
            .and_then(|id| self.voice_patch(id))
            .is_some_and(RackPatch::is_kit)
    }

    /// Resolve a conductor-scoped property (`key_for`, `time_signature_for`, etc.) active for the
    /// current editing scope, placement, or uniquely-referenced section.
    fn resolve_editing_conductor<'a, T: PartialEq>(
        &'a self,
        project: &'a Project,
        step: usize,
        song_default: T,
        query: impl Fn(&'a Project, u64, cadence_core::material::ConductorAnchor) -> T,
    ) -> T {
        if let EditScope::Placement(pid) = self.workspace.pattern_scope() {
            if let Some(block) = self.block(pid) {
                if let Some(pl) = block.as_play() {
                    let song_step = (i64::from(pl.start_step) + step as i64).max(0) as u64;
                    let owner =
                        project.conductor_owner(song_step, pl.context, block.home.instance());
                    return query(project, song_step, owner);
                }
            }
        }
        if let Some(node_id) = self.selected_node {
            if let Some(pid) = self.selected_placement {
                if let Some(block) = self.block(pid) {
                    if let Some(pl) = block.as_play() {
                        if pl.node == node_id || project.derives_from(pl.node, node_id) {
                            let local =
                                (step as i64).min(i64::from(pl.length_steps.saturating_sub(1)));
                            let song_step = (i64::from(pl.start_step) + local).max(0) as u64;
                            let owner = project.conductor_owner(
                                song_step,
                                pl.context,
                                block.home.instance(),
                            );
                            return query(project, song_step, owner);
                        }
                    }
                }
            }
            let sheets = project.sheets();
            let mut common: Option<T> = None;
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
                    let val = query(project, song_step, owner);
                    match &common {
                        None => common = Some(val),
                        Some(prev) if *prev == val => {}
                        Some(_) => return song_default,
                    }
                }
            }
            if let Some(val) = common {
                return val;
            }
        }
        song_default
    }

    /// Resolve the musical key `(root_midi, scale)` active for the current editing scope,
    /// placement, or section via `project.key_for(song_step, owner)`.
    pub(crate) fn editing_key(&self) -> (u8, &[i8]) {
        self.editing_key_at(self.workspace.pattern_state().cursor)
    }

    pub(crate) fn editing_key_at(&self, step: usize) -> (u8, &[i8]) {
        let project = self.doc.project();
        if matches!(self.workspace.pattern_scope(), EditScope::Definition) {
            if let Some(at) = self.workspace.material_state().occurrence {
                return project.key_at(u64::from(at.song_step));
            }
        }
        self.resolve_editing_conductor(
            project,
            step,
            (project.root_midi, project.scale.as_slice()),
            Project::key_for,
        )
    }

    /// Resolve the time signature active for the current editing scope, placement, or section
    /// via `project.time_signature_for(song_step, owner)`.
    pub(crate) fn editing_time_signature(&self) -> cadence_core::music::TimeSignature {
        let project = self.doc.project();
        self.resolve_editing_conductor(
            project,
            self.workspace.pattern_state().cursor,
            project.time_signature,
            Project::time_signature_for,
        )
    }

    /// MIDI note corresponding to `pitch` in the active editing key.
    pub(crate) fn editing_midi_of(&self, pitch: Pitch) -> u8 {
        let (root_midi, scale) = self.editing_key();
        pitch.midi(root_midi, scale)
    }

    /// The pitch a note written on an empty step starts from: the kit's first pad when
    /// writing for a kit, the first scale degree otherwise.
    pub(crate) fn first_note_pitch(&self) -> Pitch {
        self.selected_voice_rack_id()
            .and_then(|id| self.voice_patch(id))
            .filter(|voice| voice.is_kit())
            .and_then(RackPatch::lowest_key)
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
            _ => project.conductor_at(song_step),
        };
        let scope = project.override_scope_for(owner);
        let ctx = project.context_for(
            song_step,
            owner,
            project.inheritance_in(root_node, scope),
            self.session.perf.live_values(),
        );
        let voice_transpose = i32::from(lane.and_then(|l| l.voice.transpose).unwrap_or(0))
            + i32::from(active_pl.and_then(|pl| pl.voice.transpose).unwrap_or(0));
        let written = i32::from(midi) - voice_transpose;
        Pitch::from_midi_in_key(written.clamp(0, 127) as u8, ctx.root_midi, ctx.scale)
            .shifted_degrees(-ctx.harmony)
    }

    pub(super) fn edits_for_current_notes(&self, events: Vec<NoteEvent>) -> Result<Edit> {
        self.edits_for_notes_at_step(self.workspace.pattern_state().cursor, events)
    }

    pub(super) fn edits_for_notes_at_step(
        &self,
        step: usize,
        mut events: Vec<NoteEvent>,
    ) -> Result<Edit> {
        let step_u32 = u32::try_from(step).context("Step is out of range")?;
        for ev in &mut events {
            ev.step = step_u32;
        }
        match self.workspace.pattern_scope() {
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
                        "Derived material is a preview: open a source, vary this node, open local occurrence, or freeze"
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
        self.notes_at_step_for_edit(self.workspace.pattern_state().cursor)
    }

    pub(super) fn notes_at_step_for_edit(&self, step: usize) -> Result<Vec<NoteEvent>> {
        if let EditScope::Definition = self.workspace.pattern_scope() {
            if let Some(id) = self.selected_node {
                if matches!(
                    self.node(id).map(|n| &n.body),
                    Some(NodeBody::Notes { .. } | NodeBody::Variation { .. })
                ) {
                    let step_u32 = u32::try_from(step).context("Step is out of range")?;
                    return self.authored_notes_at(id, step_u32);
                }
            }
        }
        match self.current_value(step)? {
            NodeValue::Notes(events) => Ok(events),
            _ => bail!("Select note material"),
        }
    }

    pub(crate) fn can_edit_current_node_notes(&self) -> bool {
        let Some(id) = self.selected_node else {
            return false;
        };
        match self.workspace.pattern_scope() {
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

    /// Clamp `self.note_voice` cleanly to the voices present at `self.workspace.pattern_state().cursor`.
    pub(crate) fn clamp_note_voice(&mut self) {
        let count = self.current_step_voices().len();
        self.note_voice = self.note_voice.min(count.saturating_sub(1));
    }

    /// Audition a single MIDI note through the selected Voice Rack (or preview rack).
    pub(crate) fn attach_note_audition(&mut self, out: &mut Outcome, midi: u8, velocity: f32) {
        let rack_id = self.selected_voice_rack_id();
        self.start_transient_note_audition(out, rack_id, midi, velocity);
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

    pub(crate) fn retrack_slot(&mut self, events: &[NoteEvent], slot: StepVoiceSlot) {
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let voices = step_voices_sorted_in_key(root_midi, scale, events);
        if let Some(pos) = voices.iter().position(|v| v.slot == slot) {
            self.note_voice = pos;
        } else {
            self.note_voice = self.note_voice.min(voices.len().saturating_sub(1));
        }
        if let Some(readout) = format_voice_readout(&voices, self.note_voice, prefers_flats) {
            self.status = format!(
                "Step {} · {readout}",
                self.workspace.pattern_state().cursor + 1
            );
        }
    }

    /// Delete ONLY the selected voice at `self.workspace.pattern_state().cursor` (`x`).
    /// If an event's root is deleted and chord tones remain, promotes the next chord tone cleanly.
    pub(crate) fn delete_selected_voice(&mut self) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.note_voice = 0;
            self.status = format!(
                "Step {} is already empty",
                self.workspace.pattern_state().cursor + 1
            );
            return Ok(Outcome::default());
        }
        let Some(slot) = self.selected_slot_in(&events) else {
            return Ok(Outcome::default());
        };
        remove_voice_slot(&mut events, slot);
        let edit = self.edits_for_current_notes(events.clone())?;
        let out = self.commit_material_edit(edit)?;
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        self.note_voice = self.note_voice.min(voices.len().saturating_sub(1));
        self.status = format_voice_readout(&voices, self.note_voice, prefers_flats).map_or_else(
            || format!("Step {} cleared", self.workspace.pattern_state().cursor + 1),
            |r| format!("Deleted voice · {r}"),
        );
        Ok(out)
    }

    /// Add/stack a new chord voice on the current step.
    /// An empty step gets the first note of the instrument being written for. Otherwise the
    /// new voice sits above the highest one: two scale degrees up, or the next key for a
    /// fixed note.
    pub(crate) fn stack_chord_voice(&mut self) -> Result<Outcome> {
        ensure!(
            self.can_edit_current_node_notes(),
            "Open a literal note source or variation (Enter) or local occurrence (from Placement)"
        );
        let mut events = self.current_notes()?;
        let step_u32 = self.workspace.pattern_state().cursor as u32;
        let (target_slot, new_midi, new_vel) = if events.is_empty() {
            let ev = NoteEvent::note(step_u32, self.first_note_pitch());
            let midi = self.editing_midi_of(ev.pitch);
            let vel = ev.velocity.as_f32();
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
                velocity: highest.properties.velocity,
                gate: highest.properties.gate,
            };
            events[owner_idx].chord.push(tone);
            let slot = StepVoiceSlot::Chord {
                event: owner_idx,
                tone: events[owner_idx].chord.len() - 1,
            };
            let midi = self.editing_midi_of(tone.pitch);
            (slot, midi, tone.velocity.as_f32())
        };
        let edit = self.edits_for_current_notes(events.clone())?;
        let mut out = self.commit_material_edit(edit)?;
        self.attach_note_audition(&mut out, new_midi, new_vel);
        self.retrack_slot(&events, target_slot);
        Ok(out)
    }

    pub(crate) fn commit_step_coalesced_with_key(
        &mut self,
        events: Vec<NoteEvent>,
        key: document::CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        let edit = self.edits_for_current_notes(events)?;
        let label = format!("Edited step {}", self.workspace.pattern_state().cursor + 1);
        self.commit_coalesced(vec![edit], label, key, coalesce)
    }

    fn commit_step_coalesced(&mut self, events: Vec<NoteEvent>, coalesce: bool) -> Result<Outcome> {
        let node = self.selected_node.unwrap_or(0);
        self.commit_step_coalesced_with_key(
            events,
            document::CoalesceKey::NodeStep {
                node,
                scope: self.workspace.pattern_scope(),
                step: self.workspace.pattern_state().cursor,
            },
            coalesce,
        )
    }

    /// Cycle step trigger condition on a literal Notes or Variation node step.
    pub(crate) fn cycle_step_condition(&mut self, delta: i8) -> Result<Outcome> {
        ensure!(
            self.workspace.pattern_scope() == EditScope::Definition,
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
        let out = self.commit_material_edit(edit)?;
        self.status = format!(
            "Step {} condition → {cond_label}",
            self.workspace.pattern_state().cursor + 1
        );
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
        let out = self.commit_material_edit(edit)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Re-inherit the focused step from the underlying node (`Backspace` in `EditScope::Placement`
    /// or on a `NodeBody::Variation` in `EditScope::Definition`).
    pub(crate) fn clear_placement_step_exception(&mut self) -> Result<Outcome> {
        if let EditScope::Placement(placement_id) = self.workspace.pattern_scope() {
            let (_, place) = self.placement(placement_id).context("Placement missing")?;
            let step = self.workspace.pattern_state().cursor as u32;
            if !place.exceptions.iter().any(|e| e.step == step) {
                self.status = format!(
                    "Step {} already inherits from node definition · Esc returns",
                    self.workspace.pattern_state().cursor + 1
                );
                return Ok(Outcome::default());
            }
            let out = self.commit_material_edit(Edit::SetException {
                placement: placement_id,
                step,
                events: None,
            })?;
            self.status = format!(
                "Re-inherited step {} from node definition · Cmd/Ctrl+Z undoes",
                self.workspace.pattern_state().cursor + 1
            );
            return Ok(out);
        }
        if let Some(node_id) = self.selected_node {
            if let Some(Node {
                body: NodeBody::Variation { changes, .. },
                ..
            }) = self.node(node_id)
            {
                let step = self.workspace.pattern_state().cursor as u32;
                if !changes.iter().any(|c| c.step == step) {
                    self.status = format!(
                        "Step {} already follows base node",
                        self.workspace.pattern_state().cursor + 1
                    );
                    return Ok(Outcome::default());
                }
                let out = self.commit_material_edit(Edit::SetVariationStep {
                    node: node_id,
                    step,
                    events: None,
                })?;
                self.status = format!(
                    "Reverted variation step {} to base node · Cmd/Ctrl+Z undoes",
                    self.workspace.pattern_state().cursor + 1
                );
                return Ok(out);
            }
        }
        Ok(Outcome::default())
    }

    /// Adjust ONLY the selected voice's gate length by `delta_steps` (with undo coalescing).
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
        let next_gate = slot_gate(&events, slot)? + delta_steps;
        write_slot_gate(&mut events, slot, next_gate)?;
        let out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Adjust ONLY the selected voice's velocity by `delta` (with undo coalescing).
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
        let next_vel = slot_velocity(&events, slot)? + delta;
        write_slot_velocity(&mut events, slot, next_vel)?;
        let out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Read `(normalized_0_1, default_normalized_0_1, formatted_value_label)` for a top-ring
    /// Pattern Note [`crate::radial::NoteSculptField`] (`Velocity`, `Gate`, `Probability`).
    pub(crate) fn read_note_sculpt_field(
        &self,
        node_id: Id,
        step: usize,
        field: crate::radial::NoteSculptField,
    ) -> Option<(f32, f32, String)> {
        use crate::radial::NoteSculptField;
        use cadence_core::params::NodeParam;

        let NodeValue::Notes(events) = self
            .value_of(Some(node_id), self.workspace.pattern_scope(), step)
            .ok()?
        else {
            return None;
        };
        if events.is_empty() {
            return None;
        }
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        let voice = *voices.get(self.note_voice.min(voices.len().saturating_sub(1)))?;
        Some(match field {
            NoteSculptField::Velocity => (
                NodeParam::NotesVel.normalize(voice.properties.velocity.as_f32()),
                NodeParam::NotesVel.normalize(DEFAULT_VELOCITY),
                NodeParam::NotesVel.format_native(voice.properties.velocity.as_f32()),
            ),
            NoteSculptField::Gate => (
                NodeParam::NotesGate.normalize(voice.properties.gate.as_f32()),
                NodeParam::NotesGate.normalize(DEFAULT_GATE),
                voice.properties.gate.to_string(),
            ),
            NoteSculptField::Probability => (
                NodeParam::ChanceProb.normalize(voice.properties.probability),
                NodeParam::ChanceProb.normalize(1.0),
                NodeParam::ChanceProb.format_native(voice.properties.probability),
            ),
        })
    }

    /// Parse & validate exact text entry for a Pattern Note [`crate::radial::NoteSculptField`],
    /// returning `(native_value, live_preview_label)`.
    pub(crate) fn parse_note_sculpt_input(
        field: crate::radial::NoteSculptField,
        raw: &str,
    ) -> Result<(f32, String)> {
        use crate::radial::NoteSculptField;
        use cadence_core::params::NodeParam;

        match field {
            NoteSculptField::Velocity => {
                let v = NodeParam::NotesVel.parse_native(raw)?;
                Ok((v, NodeParam::NotesVel.format_native(v)))
            }
            NoteSculptField::Gate => {
                let v = NodeParam::NotesGate.parse_native(raw)?;
                Ok((v, format!("{v:.2} stp")))
            }
            NoteSculptField::Probability => {
                let v = NodeParam::ChanceProb.parse_native(raw)?;
                Ok((v, NodeParam::ChanceProb.format_native(v)))
            }
        }
    }

    /// Set the focused voice's [`crate::radial::NoteSculptField`] at `step` to `native`,
    /// optionally coalescing under `coalesce_key`.
    pub(crate) fn set_note_sculpt_field_native_with_key(
        &mut self,
        step: usize,
        field: crate::radial::NoteSculptField,
        native: f32,
        coalesce_key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        use crate::radial::NoteSculptField;

        let max_step = self.current_length().saturating_sub(1);
        self.workspace.pattern_state_mut().cursor = step.min(max_step);
        self.clamp_note_voice();
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · add a note first".into();
            return Ok(Outcome::default());
        }
        let slot = self
            .selected_slot_in(&events)
            .unwrap_or(StepVoiceSlot::Event(0));
        let display = match field {
            NoteSculptField::Velocity => {
                write_slot_velocity(&mut events, slot, native)?;
                format!("{:.0}%", slot_velocity(&events, slot)? * 100.0)
            }
            NoteSculptField::Gate => {
                write_slot_gate(&mut events, slot, native)?;
                format!("{:.2} stp", slot_gate(&events, slot)?)
            }
            NoteSculptField::Probability => {
                let idx = slot.event_index().min(events.len() - 1);
                let clamped = ((native * 100.0).round() / 100.0).clamp(0.0, 1.0);
                events[idx].probability = clamped;
                format!("{:.0}%", clamped * 100.0)
            }
        };
        let out = if let Some(key) = coalesce_key {
            self.commit_step_coalesced_with_key(events.clone(), key, true)?
        } else {
            let edit = self.edits_for_current_notes(events.clone())?;
            self.commit_material_edit(edit)?
        };
        self.retrack_slot(&events, slot);
        self.status = format!(
            "Step {} · {} → {display}",
            self.workspace.pattern_state().cursor + 1,
            field.label()
        );
        Ok(out)
    }

    /// Nudge a Pattern Note [`crate::radial::NoteSculptField`] at `step` (`h/l` fine, `H/L` coarse).
    pub(crate) fn nudge_note_sculpt_field(
        &mut self,
        node_id: Id,
        step: usize,
        field: crate::radial::NoteSculptField,
        dir: i8,
        coarse: bool,
    ) -> Result<Outcome> {
        use crate::radial::NoteSculptField;

        let max_step = self.current_length().saturating_sub(1);
        self.workspace.pattern_state_mut().cursor = step.min(max_step);
        self.clamp_note_voice();
        let events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · add a note first".into();
            return Ok(Outcome::default());
        }
        let slot = self
            .selected_slot_in(&events)
            .unwrap_or(StepVoiceSlot::Event(0));
        let sign = f32::from(dir.signum());
        let next = match field {
            NoteSculptField::Velocity => {
                let step_sz = if coarse { 0.15 } else { 0.05 };
                Velocity::clamped(slot_velocity(&events, slot)? + sign * step_sz).as_f32()
            }
            NoteSculptField::Gate => {
                let step_sz = if coarse { 1.0 } else { 0.25 };
                (slot_gate(&events, slot)? + sign * step_sz)
                    .clamp(param_ops::MIN_STEP_GATE, param_ops::MAX_STEP_GATE)
            }
            NoteSculptField::Probability => {
                let step_sz = if coarse { 0.20 } else { 0.05 };
                let idx = slot.event_index().min(events.len() - 1);
                (events[idx].probability + sign * step_sz).clamp(0.0, 1.0)
            }
        };
        self.set_note_sculpt_field_native_with_key(
            step,
            field,
            next,
            Some(document::CoalesceKey::NoteSculpt {
                node: node_id,
                scope: self.workspace.pattern_scope(),
                step: self.workspace.pattern_state().cursor,
                field,
            }),
        )
    }

    /// Reset a Pattern Note [`crate::radial::NoteSculptField`] at `step` to its musical default.
    pub(crate) fn reset_note_sculpt_field(
        &mut self,
        step: usize,
        field: crate::radial::NoteSculptField,
    ) -> Result<Outcome> {
        use crate::radial::NoteSculptField;

        let default_native = match field {
            NoteSculptField::Velocity => DEFAULT_VELOCITY,
            NoteSculptField::Gate => DEFAULT_GATE,
            NoteSculptField::Probability => 1.0,
        };
        self.set_note_sculpt_field_native_with_key(step, field, default_native, None)
    }

    /// Directly scrub a Pattern Note [`crate::radial::NoteSculptField`] to normalized `norm` (`0.0..=1.0`).
    pub(crate) fn set_note_sculpt_field_norm(
        &mut self,
        step: usize,
        field: crate::radial::NoteSculptField,
        norm: f32,
        key: document::CoalesceKey,
    ) -> Result<Outcome> {
        use crate::radial::NoteSculptField;
        use cadence_core::params::NodeParam;

        let native = match field {
            NoteSculptField::Velocity => NodeParam::NotesVel.denormalize(norm),
            NoteSculptField::Gate => NodeParam::NotesGate.denormalize(norm),
            NoteSculptField::Probability => NodeParam::ChanceProb.denormalize(norm),
        };
        self.set_note_sculpt_field_native_with_key(step, field, native, Some(key))
    }

    /// Select an existing voice at `(step, midi)` (auditioning it) or insert/stack a new voice
    /// on `step` with `DEFAULT_VELOCITY` and `DEFAULT_GATE`.
    pub(crate) fn select_or_insert_step_note(&mut self, step: usize, midi: u8) -> Result<Outcome> {
        self.suspend_follow();
        let max_step = self.current_length().saturating_sub(1);
        self.workspace.pattern_state_mut().cursor = step.min(max_step);
        if !self.can_edit_current_node_notes() {
            self.clamp_note_voice();
            self.status = "Derived material is read-only · open a source or freeze to edit".into();
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if let Some(pos) = voices.iter().position(|v| v.midi == midi) {
            self.note_voice = pos;
            let vel = voices[pos].properties.velocity.as_f32();
            if let Some(readout) = format_voice_readout(&voices, pos, prefers_flats) {
                self.status = format!(
                    "Step {} · {readout}",
                    self.workspace.pattern_state().cursor + 1
                );
            }
            let mut out = Outcome::default();
            self.attach_note_audition(&mut out, midi, vel);
            return Ok(out);
        }
        let pitch = self.pitch_for_midi(midi);
        let step_u32 = self.workspace.pattern_state().cursor as u32;
        let target_slot = if events.is_empty() {
            events.push(NoteEvent::note(step_u32, pitch));
            StepVoiceSlot::Event(0)
        } else {
            ensure!(
                events[0].chord.len() < MAX_CHORD_TONES,
                "Event already has maximum {} chord voices",
                MAX_CHORD_TONES + 1
            );
            events[0].chord.push(cadence_core::music::ChordTone {
                pitch,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::DEFAULT,
            });
            StepVoiceSlot::Chord {
                event: 0,
                tone: events[0].chord.len() - 1,
            }
        };
        let edit = self.edits_for_current_notes(events.clone())?;
        let mut out = self.commit_material_edit(edit)?;
        self.attach_note_audition(&mut out, midi, DEFAULT_VELOCITY);
        self.retrack_slot(&events, target_slot);
        Ok(out)
    }

    /// Paint a free polyphonic note at `(step, midi)` with `gate` (stacking onto any existing
    /// voices without overwriting other pitches) or update that voice's gate during a continuous
    /// click-drag-to-paint gesture, coalesced under `key` into a single Undo step.
    pub(crate) fn paint_step_note_with_gate_and_key(
        &mut self,
        step: usize,
        midi: u8,
        gate: f32,
        key: document::CoalesceKey,
    ) -> Result<Outcome> {
        ensure!(gate.is_finite(), "Gate must be finite");
        let clamped_gate = NoteGate::clamped(gate);
        self.suspend_follow();
        let max_step = self.current_length().saturating_sub(1);
        self.workspace.pattern_state_mut().cursor = step.min(max_step);
        if !self.can_edit_current_node_notes() {
            self.clamp_note_voice();
            self.status = "Derived material is read-only · open a source or freeze to edit".into();
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if let Some(existing) = voices.iter().find(|v| v.midi == midi) {
            write_slot_gate(&mut events, existing.slot, clamped_gate.as_f32())?;
            let out = self.commit_step_coalesced_with_key(events.clone(), key, true)?;
            self.retrack_slot(&events, existing.slot);
            return Ok(out);
        }
        let pitch = self.pitch_for_midi(midi);
        let step_u32 = self.workspace.pattern_state().cursor as u32;
        let target_slot = if events.is_empty() {
            events.push(NoteEvent::note(step_u32, pitch).with_gate(clamped_gate));
            StepVoiceSlot::Event(0)
        } else {
            ensure!(
                events[0].chord.len() < MAX_CHORD_TONES,
                "Event already has maximum {} chord voices",
                MAX_CHORD_TONES + 1
            );
            events[0].chord.push(cadence_core::music::ChordTone {
                pitch,
                velocity: Velocity::DEFAULT,
                gate: clamped_gate,
            });
            StepVoiceSlot::Chord {
                event: 0,
                tone: events[0].chord.len() - 1,
            }
        };
        let mut out = self.commit_step_coalesced_with_key(events.clone(), key, true)?;
        self.attach_note_audition(&mut out, midi, DEFAULT_VELOCITY);
        self.retrack_slot(&events, target_slot);
        Ok(out)
    }
}

/// Authoritative SPOT step-grid gate quantizer shared between note-tail drag and Quantize actions.
///
/// Snaps sub-step gates (`<= 1.0` step) to quarter-step (`0.25`) grid lines (`0.25..=1.0`)
/// and multi-step gates (`> 1.0` step) to half-step (`0.5`) grid lines (`1.0..=64.0`).
#[inline]
pub fn snap_note_gate(raw_gate: f32) -> f32 {
    let g = NoteGate::clamped(raw_gate).as_f32();
    if g <= 1.0 {
        ((g * 4.0).round() * 0.25).clamp(0.25, 1.0)
    } else {
        ((g * 2.0).round() * 0.5).clamp(1.0, 64.0)
    }
}

impl App {
    /// Create a fresh standalone root material (`Notes`, `Rhythm`, or `Values`) in one atomic
    /// undo commit and focus it inside `tile` (or the focused Pattern tile).
    pub(crate) fn create_root_material_in_tile(
        &mut self,
        tile: Option<crate::layout::TileId>,
        kind: crate::radial::RootMaterialKind,
    ) -> Result<Outcome> {
        use crate::radial::RootMaterialKind;
        use cadence_core::material::{NodeBody, ValuePoint, ValueUnit};
        use cadence_core::params::ValueMode;

        let period = self
            .doc
            .project()
            .time_signature_at(0)
            .steps_per_bar()
            .max(1) as u32;
        let (base_name, body) = match kind {
            RootMaterialKind::Notes => (
                "Notes",
                NodeBody::Notes {
                    length_steps: period,
                    events: Vec::new(),
                },
            ),
            RootMaterialKind::Rhythm => (
                "Rhythm",
                NodeBody::Rhythm {
                    steps: vec![false; period as usize],
                },
            ),
            RootMaterialKind::Values => (
                "Curve",
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.25,
                        },
                        ValuePoint {
                            step: (period / 2).max(1),
                            value: 0.75,
                        },
                    ],
                },
            ),
        };
        let name = crate::unique_name_in(
            base_name,
            self.doc.project().nodes.iter().filter_map(Node::name_str),
        );
        let out = self.apply_create_node(Some(name.clone()), body, tile)?;
        self.status = format!("Created '{name}'");
        Ok(out)
    }

    /// Quantize note start micro-timing (`offset_ticks -> 0`) and/or note gate length
    /// (`snap_note_gate`) on the active marquee selection, the focused step (when populated),
    /// or all notes in `node_id` in one atomic undo commit.
    pub(crate) fn quantize_pattern_notes(
        &mut self,
        node_id: Id,
        step: usize,
        mode: crate::radial::QuantizeMode,
    ) -> Result<Outcome> {
        use crate::radial::QuantizeMode;

        let Some(node) = self.node(node_id).cloned() else {
            bail!("Pattern node missing");
        };
        let NodeBody::Notes {
            length_steps,
            mut events,
        } = node.body
        else {
            bail!("Quantize applies to editable Notes patterns");
        };
        let has_multi = self.view_state.pattern_selection.node_id == Some(node_id)
            && !self.view_state.pattern_selection.selected_notes.is_empty();
        let step_has_notes = events.iter().any(|ev| ev.step as usize == step);

        let mut changed = 0usize;
        for ev in &mut events {
            let selected = if has_multi {
                let midi = self.editing_midi_of(ev.pitch);
                self.view_state
                    .pattern_selection
                    .selected_notes
                    .contains(&(ev.step as usize, midi))
            } else if step_has_notes {
                ev.step as usize == step
            } else {
                true
            };
            if !selected {
                continue;
            }
            let mut touched = false;
            if matches!(mode, QuantizeMode::Start | QuantizeMode::Both) && ev.offset.abs() > 1e-4 {
                ev.offset = 0.0;
                touched = true;
            }
            if matches!(mode, QuantizeMode::Gate | QuantizeMode::Both) {
                let snapped = snap_note_gate(ev.gate.as_f32());
                if (snapped - ev.gate.as_f32()).abs() > 1e-4 {
                    ev.gate = NoteGate::new(snapped)?;
                    touched = true;
                }
            }
            if touched {
                changed += 1;
            }
        }
        if changed == 0 {
            self.status = "Notes are already quantized to grid".into();
            return Ok(Outcome::default());
        }
        let kind_lbl = match mode {
            QuantizeMode::Start => "start",
            QuantizeMode::Gate => "gate",
            QuantizeMode::Both => "start & gate",
        };
        let label = format!(
            "Quantized {changed} note{} ({kind_lbl})",
            if changed == 1 { "" } else { "s" }
        );
        let out = self.commit(
            vec![Edit::PutNode {
                node: Node {
                    id: node.id,
                    name: node.name,
                    body: NodeBody::Notes {
                        length_steps,
                        events,
                    },
                },
            }],
            label.clone(),
        )?;
        self.status = format!("{label} · Cmd/Ctrl+Z undoes");
        Ok(out)
    }

    /// Create a non-destructive child `Apply` or `Variation` branch wired to `node_id` via
    /// `Action::CreateNode`, and inspect it inside `tile` (or the focused Pattern tile).
    pub(crate) fn branch_pattern_node(
        &mut self,
        tile: Option<crate::layout::TileId>,
        node_id: Id,
        preset: crate::radial::BranchPatternPreset,
    ) -> Result<Outcome> {
        use crate::radial::BranchPatternPreset;
        use cadence_core::material::{ArpMode, NodeBody, TransformOp};

        let parent_name = self
            .node(node_id)
            .context("Source pattern missing")?
            .display_name();
        let (suffix, body) = match preset {
            BranchPatternPreset::Variation => (
                "Var",
                NodeBody::Variation {
                    base: node_id,
                    changes: Vec::new(),
                },
            ),
            BranchPatternPreset::TransposeUpOctave => (
                "+12st",
                NodeBody::Apply {
                    op: TransformOp::Transpose { semitones: 12 },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::TransposeDownOctave => (
                "-12st",
                NodeBody::Apply {
                    op: TransformOp::Transpose { semitones: -12 },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::Arp => (
                "Arp",
                NodeBody::Apply {
                    op: TransformOp::Arp {
                        mode: ArpMode::Up,
                        rate: 2,
                    },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::Shift => (
                "Shift",
                NodeBody::Apply {
                    op: TransformOp::Shift { steps: 2 },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::Swing => (
                "Swing",
                NodeBody::Apply {
                    op: TransformOp::Swing { amount: 0.18 },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::Chance => (
                "Chance",
                NodeBody::Apply {
                    op: TransformOp::Chance {
                        probability: 0.75,
                        seed: 1,
                    },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::Reverse => (
                "Rev",
                NodeBody::Apply {
                    op: TransformOp::Reverse,
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
            BranchPatternPreset::Ratchet => (
                "Ratchet",
                NodeBody::Apply {
                    op: TransformOp::Ratchet { count: 2 },
                    bypassed: false,
                    main: node_id,
                    side: Vec::new(),
                },
            ),
        };
        let name = format!("{parent_name} · {suffix}");
        let out = self.apply_create_node(Some(name.clone()), body, tile)?;
        self.status = format!("Branched {name} from {parent_name}");
        Ok(out)
    }

    pub(crate) fn select_material_scope(
        &mut self,
        tile: layout::TileId,
        scope: MaterialEditScope,
    ) -> Result<()> {
        let project = self.project();
        let deck = self
            .workspace
            .layout
            .deck(tile)
            .context("Material Rack closed")?;
        ensure!(deck.kind == DeckKind::Pattern, "Select a Material Rack");
        let current = deck.state.material;
        match scope {
            MaterialEditScope::ThisVisit(id) => {
                ensure!(project.instance(id).is_some(), "Missing section visit")
            }
            MaterialEditScope::SharedSection(id) => {
                ensure!(project.section(id).is_some(), "Missing section")
            }
            MaterialEditScope::PlacementLocal(id) => {
                ensure!(self.placement(id).is_some(), "Missing placement")
            }
            MaterialEditScope::SharedSource => {}
        }
        let target = if let layout::Target::Node(id) = deck.target {
            let authored = current.edit_scope.authored_stage_id(project, id);
            Some(
                project
                    .resolve_node_override(scope.override_scope(), authored)
                    .0,
            )
        } else {
            None
        };
        let state = self
            .workspace
            .layout
            .deck_mut(tile)
            .context("Material Rack closed")?;
        state.state.material.edit_scope = scope;
        if let Some(id) = target {
            state.target = layout::Target::Node(id);
        }
        self.doc.break_coalesce();
        Ok(())
    }

    /// A shared insert redirects the output's consumers. A local insert
    /// replaces only the selected visit or section in one commit.
    pub(crate) fn insert_material_stage(
        &mut self,
        tile: layout::TileId,
        name: String,
        body: NodeBody,
    ) -> Result<Outcome> {
        use layout::MaterialEditScope;
        let source = body.main_source().context("No stage input")?;
        let state = self
            .workspace
            .layout
            .deck(tile)
            .filter(|d| d.kind == DeckKind::Pattern)
            .context("Material Rack closed")?
            .state
            .material;
        let scope = state.edit_scope;
        let project = self.project();
        let name = crate::unique_name(
            &name,
            project.nodes.iter().filter_map(Node::name_str),
            Some(120),
        );
        let id = self.doc.fresh_ids(1)?[0];
        let mut stage = Node::named(id, name.clone(), body);
        let edits = match scope {
            MaterialEditScope::SharedSource => vec![Edit::InsertStage { node: stage }],
            MaterialEditScope::PlacementLocal(_) => {
                bail!("Choose Source, Section or Visit before inserting a stage")
            }
            MaterialEditScope::ThisVisit(_) | MaterialEditScope::SharedSection(_) => {
                let authored = scope.authored_stage_id(project, source);
                let effective = project
                    .resolve_node_override(scope.override_scope(), authored)
                    .0;
                let mut edits = Vec::new();
                // An override is recursive. Preserve the original contents as
                // an upstream node before substituting its output.
                let input = if effective == authored {
                    let copy = self.doc.fresh_ids(2)?[1];
                    edits.push(Edit::ForkNode {
                        source: effective,
                        id: copy,
                        name: None,
                    });
                    copy
                } else {
                    effective
                };
                stage.body = stage
                    .body
                    .with_main_source(input)
                    .context("Stage cannot receive input")?;
                edits.push(Edit::PutNode { node: stage });
                edits.push(scope.override_edit(authored, Some(id))?);
                self.doc.inherit_material_drivers(&mut edits)?;
                edits
            }
        };
        let out = self.commit(edits, format!("Added stage {name}"))?;
        self.select_material_stage_in_tile(tile, id, None, scope.override_scope().is_none())?;
        Ok(out)
    }

    /// in a single undoable commit so all branches in that visit/section follow automatically.
    pub(crate) fn fork_material_node_in_scope(
        &mut self,
        tile: crate::layout::TileId,
        node_id: Id,
    ) -> Result<Outcome> {
        use crate::layout::MaterialEditScope;

        let edit_scope = self
            .workspace
            .layout
            .deck(tile)
            .map(|d| d.state.material.edit_scope)
            .unwrap_or_default();
        let source_name = self
            .node(node_id)
            .context("Material node missing")?
            .display_name();

        match edit_scope {
            MaterialEditScope::ThisVisit(_) | MaterialEditScope::SharedSection(_) => {
                let authored = edit_scope.authored_stage_id(self.project(), node_id);
                let id = self.doc.fresh_ids(1)?[0];
                let name = crate::unique_name_in(
                    &format!("{source_name} · Fork"),
                    self.project().nodes.iter().filter_map(Node::name_str),
                );
                let mut edits = vec![
                    Edit::ForkNode {
                        source: node_id,
                        id,
                        name: Some(name.clone()),
                    },
                    edit_scope.override_edit(authored, Some(id))?,
                ];
                self.doc.inherit_material_drivers(&mut edits)?;
                let out = self.commit(edits, format!("Forked {name}"))?;
                self.select_material_stage_in_tile(tile, id, None, false)?;
                Ok(out)
            }
            MaterialEditScope::SharedSource | MaterialEditScope::PlacementLocal(_) => {
                self.apply_fork_node(node_id, None, Some(tile))
            }
        }
    }

    /// Clear an active visit- or section-scoped `node_override` for `authored_node` on `tile`.
    pub(crate) fn clear_material_scope_override(
        &mut self,
        tile: crate::layout::TileId,
        authored_node: Id,
    ) -> Result<Outcome> {
        use crate::layout::MaterialEditScope;

        let edit_scope = self
            .workspace
            .layout
            .deck(tile)
            .map(|d| d.state.material.edit_scope)
            .unwrap_or_default();
        let out = match edit_scope {
            MaterialEditScope::ThisVisit(inst_id) => {
                self.apply_set_instance_node_override(inst_id, authored_node, None)?
            }
            MaterialEditScope::SharedSection(sec_id) => {
                self.apply_set_section_node_override(sec_id, authored_node, None)?
            }
            _ => Outcome::default(),
        };
        if self.node(authored_node).is_some() {
            self.select_material_stage_in_tile(tile, authored_node, None, false)?;
        }
        Ok(out)
    }

    /// Toggle `bypassed` on an `Apply` transform node cleanly through `Action::SetNodeBypass`.
    pub(crate) fn toggle_transform_bypass(&mut self, node_id: Id) -> Result<Outcome> {
        let Some(node) = self.node(node_id) else {
            return Ok(Outcome::default());
        };
        let NodeBody::Apply { bypassed, .. } = node.body else {
            return Ok(Outcome::default());
        };
        self.apply_set_node_bypass(node_id, !bypassed)
    }

    /// Cycle discrete transform mode (currently `ArpMode` on `TransformOp::Arp`).
    pub(crate) fn cycle_transform_mode(&mut self, node_id: Id) -> Result<Outcome> {
        use cadence_core::material::{ArpMode, NodeBody, TransformOp};

        let Some(mut node) = self.node(node_id).cloned() else {
            return Ok(Outcome::default());
        };
        let next_label = match &mut node.body {
            NodeBody::Apply {
                op: TransformOp::Arp { mode, .. },
                ..
            } => {
                let idx = ArpMode::ALL.iter().position(|m| m == mode).unwrap_or(0);
                let next = ArpMode::ALL[(idx + 1) % ArpMode::ALL.len()];
                *mode = next;
                next.label()
            }
            _ => return Ok(Outcome::default()),
        };
        let out = self.commit_material_edit(Edit::PutNode { node })?;
        self.status = format!("Arp mode → {next_label}");
        Ok(out)
    }

    /// Clear all authored notes/hits/breakpoints (or `Variation` step overrides) in one Undo step.
    pub(crate) fn clear_pattern_node(&mut self, node_id: Id) -> Result<Outcome> {
        let Some(mut node) = self.node(node_id).cloned() else {
            return Ok(Outcome::default());
        };
        let name = node.display_name();
        let changed = match &mut node.body {
            NodeBody::Notes { events, .. } => {
                let had = !events.is_empty();
                events.clear();
                had
            }
            NodeBody::Rhythm { steps } => {
                let had = steps.iter().any(|&on| on);
                steps.fill(false);
                had
            }
            NodeBody::Values { points, .. } => {
                let had = !points.is_empty();
                points.clear();
                had
            }
            NodeBody::Variation { changes, .. } => {
                let had = !changes.is_empty();
                changes.clear();
                had
            }
            _ => {
                self.status =
                    "Derived transform cannot be cleared directly · edit its source".into();
                return Ok(Outcome::default());
            }
        };
        if !changed {
            self.status = format!("{name} is already empty");
            return Ok(Outcome::default());
        }
        let out = self.commit_material_edit(Edit::PutNode { node })?;
        self.clear_pattern_multi_selection();
        self.status = format!("Cleared {name} · Cmd/Ctrl+Z undoes");
        Ok(out)
    }

    /// Clear every authored voice matching `midi` across all steps in a literal `Notes` node
    /// (ideal for clearing a single drum row like Hi-Hats or Snare in one click).
    pub(crate) fn clear_pattern_pitch_row(&mut self, node_id: Id, midi: u8) -> Result<Outcome> {
        let Some(mut node) = self.node(node_id).cloned() else {
            return Ok(Outcome::default());
        };
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let NodeBody::Notes { events, .. } = &mut node.body else {
            return Ok(Outcome::default());
        };
        let mut removed = 0usize;
        let mut next_events = Vec::with_capacity(events.len());
        for mut ev in events.drain(..) {
            let main_matches = ev.pitch.midi(root_midi, scale) == midi;
            let before_chords = ev.chord.len();
            ev.chord
                .retain(|ct| ct.pitch.midi(root_midi, scale) != midi);
            removed += before_chords - ev.chord.len();
            if main_matches {
                removed += 1;
                if let Some(promoted) = ev.chord.first().cloned() {
                    ev.chord.remove(0);
                    ev.pitch = promoted.pitch;
                    ev.velocity = promoted.velocity;
                    ev.gate = promoted.gate;
                    next_events.push(ev);
                }
            } else {
                next_events.push(ev);
            }
        }
        if removed == 0 {
            self.status = format!(
                "No notes on {} to clear",
                cadence_core::music::note_name_in_key(midi, prefers_flats)
            );
            return Ok(Outcome::default());
        }
        *events = next_events;
        let out = self.commit_material_edit(Edit::PutNode { node })?;
        self.clamp_note_voice();
        self.clear_pattern_multi_selection();
        self.status = format!(
            "Cleared {removed} {} note{} · Cmd/Ctrl+Z undoes",
            cadence_core::music::note_name_in_key(midi, prefers_flats),
            if removed == 1 { "" } else { "s" }
        );
        Ok(out)
    }

    /// Double-click deletion addresses the particular hit, including repeated pitches.
    pub(crate) fn delete_step_note_voice(
        &mut self,
        step: usize,
        voice: usize,
        midi: u8,
    ) -> Result<Outcome> {
        self.suspend_follow();
        let max_step = self.current_length().saturating_sub(1);
        self.workspace.pattern_state_mut().cursor = step.min(max_step);
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if voices.get(voice).is_none_or(|v| v.midi != midi) {
            return Ok(Outcome::default());
        }
        self.note_voice = voice;
        self.delete_selected_voice()
    }

    /// Move or copy one captured voice, preserving its fractional onset.
    pub(crate) fn move_or_duplicate_step_note(
        &mut self,
        source: crate::pointer::PatternNoteSource,
        to_step: usize,
        to_midi: u8,
        duplicate: bool,
        coalesce_key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        self.suspend_follow();
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        use crate::pointer::PatternNoteSource;
        let (src_step, from_voice, from_midi) = match source {
            PatternNoteSource::Hit { step, voice, midi } => (step, voice, midi),
            PatternNoteSource::Dragged { step, midi } => {
                if !self.pointer_drag.active
                    || self.pointer_drag.edits_committed == 0
                    || self.workspace.pattern_state().cursor != step
                {
                    return Ok(Outcome::default());
                }
                (step, self.note_voice, midi)
            }
        };
        let max_step = self.current_length().saturating_sub(1);
        if src_step > max_step {
            return Ok(Outcome::default());
        }
        let dst_step = to_step.min(max_step);
        let to_midi = to_midi.min(127);
        if src_step == dst_step && from_midi == to_midi {
            self.workspace.pattern_state_mut().cursor = dst_step;
            return Ok(Outcome::default());
        }

        let mut src_events = self.notes_at_step_for_edit(src_step)?;
        let saved_cursor = self.workspace.pattern_state().cursor;
        self.workspace.pattern_state_mut().cursor = src_step;
        let (root_midi, scale_owned) = {
            let (r, s) = self.editing_key();
            (r, s.to_vec())
        };
        let scale = scale_owned.as_slice();
        let src_voices = step_voices_sorted_in_key(root_midi, scale, &src_events);
        let Some(&src_voice) = src_voices.get(from_voice).filter(|v| v.midi == from_midi) else {
            self.workspace.pattern_state_mut().cursor = saved_cursor;
            return Ok(Outcome::default());
        };

        self.workspace.pattern_state_mut().cursor = dst_step;
        let new_pitch = self.pitch_for_midi(to_midi);
        let (dst_root, dst_scale) = self.editing_key();
        let dst_scale = dst_scale.to_vec();
        self.workspace.pattern_state_mut().cursor = saved_cursor;

        let velocity = src_voice.properties.velocity.as_f32();
        let is_moved_voice = |voice: &StepVoiceInfo| {
            voice.midi == to_midi && voice.properties.offset == src_voice.properties.offset
        };
        if src_step == dst_step {
            if duplicate {
                insert_voice_into_step_events(
                    root_midi,
                    scale,
                    &mut src_events,
                    dst_step,
                    new_pitch,
                    src_voice.properties,
                );
            } else if src_voices.iter().any(is_moved_voice) {
                return Ok(Outcome::default());
            } else if let Some(p) = voice_pitch_mut(&mut src_events, src_voice.slot) {
                *p = new_pitch;
            }
            self.workspace.pattern_state_mut().cursor = dst_step;
            let edit = self.edits_for_notes_at_step(dst_step, src_events.clone())?;
            let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
            let mut out = match coalesce_key {
                Some(key) => self.commit_coalesced(
                    vec![edit],
                    format!(
                        "Note → {}",
                        cadence_core::music::note_name_in_key(to_midi, prefers_flats)
                    ),
                    key,
                    true,
                )?,
                None => self.commit_material_edit(edit)?,
            };
            self.attach_note_audition(&mut out, to_midi, velocity);
            let dst_voices = step_voices_sorted_in_key(root_midi, scale, &src_events);
            if let Some(pos) = dst_voices.iter().position(is_moved_voice) {
                self.note_voice = pos;
            }
            return Ok(out);
        }

        let mut dst_events = self.notes_at_step_for_edit(dst_step)?;
        // Different fractional onsets can share a pitch. A collision at the
        // same onset keeps both the stationary and the captured voice intact.
        if !duplicate
            && dst_events.iter().any(|event| {
                event.offset == src_voice.properties.offset
                    && event_contains_midi(event, dst_root, &dst_scale, to_midi)
            })
        {
            return Ok(Outcome::default());
        }
        insert_voice_into_step_events(
            dst_root,
            &dst_scale,
            &mut dst_events,
            dst_step,
            new_pitch,
            src_voice.properties,
        );
        let mut edits = Vec::new();
        if !duplicate {
            remove_voice_slot(&mut src_events, src_voice.slot);
            edits.push(self.edits_for_notes_at_step(src_step, src_events)?);
        }
        edits.push(self.edits_for_notes_at_step(dst_step, dst_events.clone())?);
        self.workspace.pattern_state_mut().cursor = dst_step;
        let prefers_flats = cadence_core::music::key_prefers_flats(dst_root, &dst_scale);
        let note_lbl = cadence_core::music::note_name_in_key(to_midi, prefers_flats);
        let label = if duplicate {
            format!("Duplicated note → step {} · {note_lbl}", dst_step + 1)
        } else {
            format!("Moved note → step {} · {note_lbl}", dst_step + 1)
        };
        let mut out = match coalesce_key {
            Some(key) => self.commit_coalesced(edits, label, key, true)?,
            None => self.commit_material(edits, label)?,
        };
        self.attach_note_audition(&mut out, to_midi, velocity);
        let updated_voices = step_voices_sorted_in_key(dst_root, &dst_scale, &dst_events);
        if let Some(pos) = updated_voices.iter().position(is_moved_voice) {
            self.note_voice = pos;
        } else {
            self.clamp_note_voice();
        }
        Ok(out)
    }

    /// A marquee identifies (step, pitch) cells, including chords and repeated
    /// hits. An unselected handle addresses just its exact sorted voice.
    pub(crate) fn adjust_pattern_voices(
        &mut self,
        step: usize,
        voice: usize,
        adjustment: VoiceAdjustment,
        key: document::CoalesceKey,
    ) -> Result<Outcome> {
        if step >= self.current_length() || !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let events = self.notes_at_step_for_edit(step)?;
        let (root, scale) = self.editing_key_at(step);
        let Some(&anchor) = step_voices_sorted_in_key(root, scale, &events).get(voice) else {
            return Ok(Outcome::default());
        };
        let mut delta = adjustment.delta(anchor.properties)?;
        let selection = &self.view_state.pattern_selection;
        let grouped = selection.matches_context(self.selected_node, self.workspace.pattern_scope())
            && selection.selected_notes.contains(&(step, anchor.midi));
        let (min, max) = adjustment.bounds();
        let mut changes = Vec::new();
        if grouped {
            let mut last_step = None;
            for &(s, _) in &selection.selected_notes {
                if last_step == Some(s) {
                    continue;
                }
                last_step = Some(s);
                let events = self.notes_at_step_for_edit(s)?;
                let (root, scale) = self.editing_key_at(s);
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
            return Ok(Outcome::default());
        }
        let mut edits = Vec::with_capacity(changes.len());
        let mut count = 0;
        for (s, mut events, voices) in changes {
            count += voices.len();
            for note in voices {
                adjustment.apply(&mut events, note, delta)?;
            }
            edits.push(self.edits_for_notes_at_step(s, events)?);
        }
        self.suspend_follow();
        self.workspace.pattern_state_mut().cursor = step;
        self.note_voice = voice;
        let selection = grouped.then(|| self.view_state.pattern_selection.clone());
        let label = match adjustment {
            VoiceAdjustment::Gate(_) => "Resized",
            VoiceAdjustment::Velocity(_) => "Adjusted velocity on",
        };
        let out = self.commit_coalesced(
            edits,
            format!("{label} {count} note{}", if count == 1 { "" } else { "s" }),
            key,
            true,
        )?;
        if let Some(mut selection) = selection {
            selection.node_id = self.selected_node;
            self.view_state.pattern_selection = selection;
        }
        Ok(out)
    }

    /// Set a `NodeBody::Values` point at `index`, clamping/quantizing according to the node's
    /// `ValueUnit` (`0.0..=1.0` for `Normalized`, integer `-63..=63` for `Degrees`).
    pub(crate) fn set_value_point_with_key(
        &mut self,
        index: usize,
        value: f32,
        key: document::CoalesceKey,
    ) -> Result<Outcome> {
        ensure!(value.is_finite(), "Value must be finite");
        self.suspend_follow();
        let Some(node_id) = self.selected_node else {
            return Ok(Outcome::default());
        };
        let Some((unit, period)) = self.node(node_id).and_then(|n| match &n.body {
            NodeBody::Values { unit, period, .. } => Some((*unit, *period as usize)),
            _ => None,
        }) else {
            return Ok(Outcome::default());
        };
        let step = index.min(period.saturating_sub(1));
        self.workspace.pattern_state_mut().cursor = step;
        let clamped = match unit {
            ValueUnit::Normalized => value.clamp(0.0, 1.0),
            ValueUnit::Degrees => value.round().clamp(-63.0, 63.0),
        };
        let label = format!("Step {} value → {clamped:.2}", step + 1);
        self.commit_coalesced(
            vec![Edit::SetValue {
                node: node_id,
                step: step as u32,
                value: Some(clamped),
            }],
            label,
            key,
            true,
        )
    }

    /// Apply a quick pattern transform (`Transpose`, `Reverse`, `Invert`, `DoubleLength`,
    /// `HalveLength`) across literal `Notes`, `Rhythm`, and `Values` nodes (or wrap derived
    /// `Notes` nodes on `Transpose`), preserving scale-degree pitches on `Invert` and clamping
    /// `cursor` on `HalveLength`.
    pub(crate) fn apply_pattern_quick_transform(
        &mut self,
        node_id: Id,
        op: crate::radial::PatternQuickTransform,
    ) -> Result<Outcome> {
        use crate::radial::PatternQuickTransform;
        use crate::ChainSite;
        use cadence_core::material::{NodeType, ValuePoint, MAX_LITERAL_STEPS};

        let mut node = self.node(node_id).context("Pattern node missing")?.clone();
        let scale_len = self.doc.project().scale.len().max(1) as i16;
        let mut clamp_cursor_to: Option<usize> = None;

        let label = match (&mut node.body, op) {
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::Transpose(semi),
            ) => {
                let shift_pitch = |p: &mut Pitch| match p {
                    Pitch::Midi(m) => {
                        *m = (*m as i16 + i16::from(semi)).clamp(0, 127) as u8;
                    }
                    Pitch::Degree { degree, .. } => {
                        let octaves = i16::from(semi) / 12;
                        if octaves != 0 {
                            *degree = degree
                                .saturating_add(octaves.saturating_mul(scale_len))
                                .clamp(-63, 63);
                        } else {
                            *degree = degree.saturating_add(i16::from(semi)).clamp(-63, 63);
                        }
                    }
                };
                for ev in events.iter_mut() {
                    shift_pitch(&mut ev.pitch);
                    for tone in &mut ev.chord {
                        shift_pitch(&mut tone.pitch);
                    }
                }
                let _ = length_steps;
                format!("Transposed '{}' {semi:+} st", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::Reverse,
            ) => {
                let len = (*length_steps).max(1);
                for ev in events.iter_mut() {
                    ev.step = len.saturating_sub(1).saturating_sub(ev.step.min(len - 1));
                }
                events.sort_by(|a, b| {
                    a.step
                        .cmp(&b.step)
                        .then_with(|| a.offset.total_cmp(&b.offset))
                });
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Notes { events, .. }, PatternQuickTransform::Invert) => {
                if let Some(first_pitch) = events.first().map(|e| e.pitch) {
                    let pivot_midi = self.editing_midi_of(first_pitch);
                    let pivot_deg = match first_pitch {
                        Pitch::Degree { degree, .. } => Some(degree),
                        Pitch::Midi(_) => None,
                    };
                    let invert_pitch = |p: &mut Pitch| match (*p, pivot_deg) {
                        (Pitch::Degree { degree, accidental }, Some(pdeg)) => {
                            *p = Pitch::Degree {
                                degree: (pdeg.saturating_mul(2).saturating_sub(degree))
                                    .clamp(-63, 63),
                                accidental: accidental.saturating_neg().clamp(-2, 2),
                            };
                        }
                        _ => {
                            let m = self.editing_midi_of(*p);
                            let mirrored =
                                (i16::from(pivot_midi) * 2 - i16::from(m)).clamp(0, 127) as u8;
                            *p = Pitch::Midi(mirrored);
                        }
                    };
                    for ev in events.iter_mut() {
                        invert_pitch(&mut ev.pitch);
                        for tone in &mut ev.chord {
                            invert_pitch(&mut tone.pitch);
                        }
                    }
                }
                format!("Inverted '{}'", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::DoubleLength,
            ) => {
                let old_len = (*length_steps).max(1);
                let new_len = old_len.saturating_mul(2);
                ensure!(
                    new_len as usize <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let extra: Vec<NoteEvent> = events
                    .iter()
                    .map(|e| {
                        let mut c = e.clone();
                        c.step = c.step.saturating_add(old_len);
                        c
                    })
                    .collect();
                events.extend(extra);
                *length_steps = new_len;
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::HalveLength,
            ) => {
                let new_len = (*length_steps / 2).max(1);
                events.retain(|e| e.step < new_len);
                *length_steps = new_len;
                clamp_cursor_to = Some(new_len as usize);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::Reverse) => {
                steps.reverse();
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::Invert) => {
                for hit in steps.iter_mut() {
                    *hit = !*hit;
                }
                format!("Inverted '{}'", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::DoubleLength) => {
                let new_len = steps.len().saturating_mul(2);
                ensure!(
                    new_len <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let copy = steps.clone();
                steps.extend(copy);
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::HalveLength) => {
                let new_len = (steps.len() / 2).max(1);
                steps.truncate(new_len);
                clamp_cursor_to = Some(new_len);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::Reverse) => {
                let len = (*period).max(1);
                for pt in points.iter_mut() {
                    pt.step = len.saturating_sub(1).saturating_sub(pt.step.min(len - 1));
                }
                points.sort_by_key(|p| p.step);
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Values { unit, points, .. }, PatternQuickTransform::Invert) => {
                for pt in points.iter_mut() {
                    pt.value = match unit {
                        ValueUnit::Normalized => (1.0 - pt.value).clamp(0.0, 1.0),
                        ValueUnit::Degrees => (-pt.value).clamp(-63.0, 63.0),
                    };
                }
                format!("Inverted '{}'", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::DoubleLength) => {
                let old_len = (*period).max(1);
                let new_len = old_len.saturating_mul(2);
                ensure!(
                    new_len as usize <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let extra: Vec<ValuePoint> = points
                    .iter()
                    .map(|p| ValuePoint {
                        step: p.step.saturating_add(old_len),
                        value: p.value,
                    })
                    .collect();
                points.extend(extra);
                *period = new_len;
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::HalveLength) => {
                let new_len = (*period / 2).max(1);
                points.retain(|p| p.step < new_len);
                if points.is_empty() {
                    points.push(ValuePoint {
                        step: 0,
                        value: 0.0,
                    });
                }
                *period = new_len;
                clamp_cursor_to = Some(new_len as usize);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (_, PatternQuickTransform::Transpose(semi))
                if self.doc.project().node_type(node_id).ok() == Some(NodeType::Notes) =>
            {
                return self.apply_wrap(
                    ChainSite::Node(node_id),
                    TransformOp::Transpose {
                        semitones: i16::from(semi),
                    },
                    Vec::new(),
                    None,
                );
            }
            _ => bail!("Quick transform applies to literal Notes, Rhythm, or Values patterns"),
        };

        let out = self.commit_material(vec![Edit::PutNode { node }], label)?;
        if let Some(new_len) = clamp_cursor_to {
            self.workspace.pattern_state_mut().cursor = self
                .workspace
                .pattern_state()
                .cursor
                .min(new_len.saturating_sub(1));
            self.note_voice = 0;
        }
        Ok(out)
    }

    /// Shift the focused note event's sub-step micro-timing offset (`(`/`)` musical grid snap,
    /// `n`/`N` fine ±0.05 step), preserving focus on the moved sub-step event.
    pub(crate) fn edit_selected_voice_offset(
        &mut self,
        direction: i8,
        grid: bool,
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
        let cur = events[idx].offset;
        let next = if grid {
            const EPS: f32 = 1e-3;
            if direction > 0 {
                SUB_STEP_GRID
                    .iter()
                    .copied()
                    .find(|&pos| pos > cur + EPS)
                    .unwrap_or(*SUB_STEP_GRID.last().unwrap())
            } else {
                SUB_STEP_GRID
                    .iter()
                    .rev()
                    .copied()
                    .find(|&pos| pos < cur - EPS)
                    .unwrap_or(0.0)
            }
        } else {
            (((cur + f32::from(direction) * 0.05) * 100.0).round() / 100.0)
                .clamp(0.0, MAX_SUB_STEP_OFFSET)
        };
        events[idx].offset = (next * 10_000.0).round() / 10_000.0;
        let out = self.commit_step_coalesced(events.clone(), coalesce)?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Set the focused note event's exact sub-step offset (`0.0..=0.99`).
    pub(crate) fn set_selected_voice_offset(&mut self, offset: f32) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.status = "Empty step · press o or i to add a note first".into();
            return Ok(Outcome::default());
        }
        let slot = self
            .selected_slot_in(&events)
            .unwrap_or(StepVoiceSlot::Event(0));
        let idx = slot.event_index().min(events.len() - 1);
        events[idx].offset = (offset.clamp(0.0, 0.99) * 10_000.0).round() / 10_000.0;
        let edit = self.edits_for_current_notes(events.clone())?;
        let out = self.commit_material_edit(edit)?;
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
            return self.nudge_param(ParamRef::Node { node, param }, direction, coarse, coalesce);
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
                let idx = self.workspace.pattern_state().cursor % steps.len();
                self.commit_material_edit(Edit::SetRhythm {
                    node: id,
                    step: idx,
                    active: !steps[idx],
                })
            }
            NodeBody::Values { .. } => self.commit_material_edit(Edit::SetValue {
                node: id,
                step: self.workspace.pattern_state().cursor as u32,
                value: None,
            }),
            _ => {
                let events = self.current_notes()?;
                let next = if events.is_empty() {
                    vec![NoteEvent::note(
                        self.workspace.pattern_state().cursor as u32,
                        self.first_note_pitch(),
                    )]
                } else {
                    Vec::new()
                };
                let edit = self.edits_for_current_notes(next)?;
                let out = self.commit_material_edit(edit)?;
                self.clamp_note_voice();
                Ok(out)
            }
        }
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
    fn moving_and_copying_a_chord_tone_retains_its_trigger_and_per_voice_dynamics() {
        let mut project = Project::demo();
        let tone = ChordTone {
            pitch: Pitch::Midi(67),
            velocity: Velocity::new(0.32).unwrap(),
            gate: NoteGate::new(2.75).unwrap(),
        };
        let source = NoteEvent::midi(0, 60)
            .with_offset(0.5)
            .with_probability(0.4)
            .with_condition(StepCondition { turn: 2, every: 3 })
            .with_retrigger(2)
            .with_chord(vec![tone]);
        let other = NoteEvent::midi(1, 60)
            .with_offset(0.5)
            .with_probability(0.4)
            .with_retrigger(2);
        let id = project.nodes[0].id;
        let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
            panic!("expected motif")
        };
        *events = vec![source.clone(), other.clone()];
        let mut app = App::new_in_memory(project, PathBuf::from("voices.json")).unwrap();
        app.apply(Action::SelectNode { node: id }).unwrap();
        app.workspace.set_pattern_scope(EditScope::Definition);
        app.move_or_duplicate_step_note(
            crate::pointer::PatternNoteSource::Hit {
                step: 0,
                midi: 67,
                voice: 1,
            },
            1,
            69,
            true,
            None,
        )
        .unwrap();
        let copied = app.notes_at_step_for_edit(1).unwrap();
        assert_eq!(copied.len(), 2);
        assert!(copied.contains(&other));
        let copy = copied
            .iter()
            .find(|e| e.condition == source.condition)
            .unwrap();
        assert_eq!(copy.velocity, tone.velocity);
        assert_eq!(copy.gate, tone.gate);
        assert_eq!(copy.offset, source.offset);
        assert_eq!(copy.probability, source.probability);
        assert_eq!(copy.retrigger, source.retrigger);
        assert_eq!(app.notes_at_step_for_edit(0).unwrap(), vec![source.clone()]);
        app.move_or_duplicate_step_note(
            crate::pointer::PatternNoteSource::Hit {
                step: 0,
                midi: 67,
                voice: 1,
            },
            1,
            71,
            false,
            None,
        )
        .unwrap();
        let moved = app.notes_at_step_for_edit(1).unwrap();
        assert_eq!(moved.len(), 2);
        let merged = moved
            .iter()
            .find(|e| e.condition == source.condition)
            .unwrap();
        assert_eq!(merged.chord.len(), 1);
        assert_eq!(merged.chord[0].velocity, tone.velocity);
        assert_eq!(merged.chord[0].gate, tone.gate);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.notes_at_step_for_edit(0).unwrap(), vec![source]);
        assert_eq!(app.notes_at_step_for_edit(1).unwrap(), copied);
    }

    #[test]
    fn editing_key_spells_typed_notes_in_section_key_instead_of_song_key() {
        let mut project = Project::empty();
        // Song key is C major (MIDI 60).
        project.root_midi = 60;
        project.scale = named_scale("major").unwrap();
        let rack_id = 100;
        let lane_id = 101;
        let node_id = 102;
        let sec_id = 103;
        let pl_id = 104;
        let inst_sec_id = 105;
        project.racks.push(cadence_core::mixer::Rack::voice(
            rack_id,
            "Lead",
            RackPatch::from_template(RackTemplate::Synth),
        ));
        project.nodes.push(Node {
            id: node_id,
            name: Some("ChorusLead".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        });
        project.lanes.push(Lane::new(lane_id, "Lead", rack_id));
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
        app.set_selected_rack(RackRef::Rack(rack_id));
        app.selected_node = Some(node_id);
        app.selected_placement = Some(pl_id);
        app.arrange_ui.step = 16;

        // In Definition scope tied to the Chorus placement, editing_key resolves G major (67).
        assert_eq!(app.editing_key(), (67, g_major.as_slice()));
        // Typing G4 (MIDI 67) spells as degree 1 of G major (not degree 5 of C major).
        assert_eq!(app.pitch_for_midi(67), Pitch::degree(1));
        assert_eq!(app.editing_midi_of(Pitch::degree(1)), 67);

        // In Placement exception scope, painting G4 (MIDI 67) writes a degree-1 exception.
        app.workspace.set_pattern_scope(EditScope::Placement(pl_id));
        app.workspace.pattern_state_mut().cursor = 0;
        app.apply_pointer_op(crate::PointerOp::PaintPatternNote {
            step: 0,
            midi: 67,
            gate: 0.9,
        })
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
        let rack_id = 100;
        let lane_id = 101;
        let base_id = 102;
        let var_id = 103;
        project.racks.push(cadence_core::mixer::Rack::voice(
            rack_id,
            "Lead",
            RackPatch::from_template(RackTemplate::Synth),
        ));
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
        project.lanes.push(Lane::new(lane_id, "Lead", rack_id));

        let mut app =
            App::new_in_memory(project, PathBuf::from("/tmp/variation-edit.json")).unwrap();
        app.selected_lane = Some(lane_id);
        app.set_selected_rack(RackRef::Rack(rack_id));
        app.selected_node = Some(var_id);
        app.workspace.set_pattern_scope(EditScope::Definition);
        app.workspace.pattern_state_mut().cursor = 0;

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

    #[test]
    fn sub_step_edit_controls_add_subdivide_grid_nudge_voice_focus_and_undo() {
        let mut project = Project::empty();
        let rack_id = 2;
        let node_id = 3;
        let lane_id = 4;
        project.racks.push(cadence_core::mixer::Rack::voice(
            rack_id,
            "Lead",
            cadence_core::rack::RackPatch::default_synth(),
        ));
        project.nodes.push(Node::named(
            node_id,
            "Motif",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        project.lanes.push(Lane::new(lane_id, "Lead", rack_id));

        let mut app = App::new_in_memory(project, PathBuf::from("/tmp/substep-edit.json")).unwrap();
        app.apply(Action::SelectNode { node: node_id }).unwrap();
        assert_eq!(app.workspace.pattern_state().cursor, 0);

        app.open_deck(crate::layout::DeckKind::Pattern).unwrap();

        // Split step 0 into 2 sub-steps via Note Radial (`Q -> S -> 2`) to add a hit at +0.50.
        app.press_keys(["q", "s", "2"]).unwrap();
        let step0 = app.current_notes().unwrap();
        assert_eq!(step0.len(), 2);
        assert!((step0[0].offset - 0.0).abs() < 1e-4);
        assert!((step0[1].offset - 0.5).abs() < 1e-4);

        let focused_offsets = |app: &App| -> Vec<f32> {
            let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
            fv.decks
                .into_iter()
                .find_map(|d| match d.view {
                    crate::view::DeckView::Pattern(pv) => match pv.content {
                        crate::view::PatternContentView::Notes { sub_notes, .. } => Some(
                            sub_notes
                                .into_iter()
                                .filter(|sn| sn.focused_voice)
                                .map(|sn| sn.offset)
                                .collect(),
                        ),
                        _ => None,
                    },
                    _ => None,
                })
                .unwrap_or_default()
        };

        // Select voice 1 (+0.50 pill) via pointer op, nudge +0.05s via Note Radial (`Q -> S -> E`),
        // then select voice 0 (downbeat 0.00 pill).
        app.apply_pointer_op(crate::PointerOp::SelectPatternNote { step: 0, voice: 1 })
            .unwrap();
        let foc = focused_offsets(&app);
        assert_eq!(foc.len(), 1);
        assert!((foc[0] - 0.5).abs() < 1e-4);

        app.press_keys(["q", "s", "e"]).unwrap();
        assert!((app.current_notes().unwrap()[1].offset - 0.55).abs() < 1e-2);

        app.apply_pointer_op(crate::PointerOp::SelectPatternNote { step: 0, voice: 0 })
            .unwrap();
        let foc2 = focused_offsets(&app);
        assert_eq!(foc2.len(), 1);
        assert!((foc2[0] - 0.0).abs() < 1e-4);

        // Undo back to single downbeat note, then split into triplets (`Q -> S -> 3`), then Undo back to 1.
        app.press_keys(["Ctrl+z", "Ctrl+z"]).unwrap();
        assert_eq!(app.current_notes().unwrap().len(), 1);
        app.press_keys(["q", "s", "3"]).unwrap();
        let ev3 = app.current_notes().unwrap();
        assert_eq!(ev3.len(), 3);
        assert!((ev3[1].offset - (1.0 / 3.0)).abs() < 1e-3);
        assert!((ev3[2].offset - (2.0 / 3.0)).abs() < 1e-3);
        app.press_keys(["Ctrl+z"]).unwrap();
        let ev1 = app.current_notes().unwrap();
        assert_eq!(ev1.len(), 1);
        assert!((ev1[0].offset - 0.0).abs() < 1e-4);

        // Exact fractional offset via ValueInputTarget::NoteOffset + Ctrl+z Undo!
        app.begin_note_offset_value_input().unwrap();
        app.press_keys([KeyStep::text("2/3"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.current_notes().unwrap()[0].offset - (2.0 / 3.0)).abs() < 1e-3);
        app.press_keys(["Ctrl+z"]).unwrap();
        assert!((app.current_notes().unwrap()[0].offset - 0.0).abs() < 1e-4);
    }

    #[test]
    fn mixed_meter_sections_project_bar_map_chrome_arrange_and_pattern_grid() {
        use cadence_core::material::{ConductorSlots, Placement, Section, SectionInstance};
        use cadence_core::music::TimeSignature;

        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(12).unwrap(); // 4 bars 4/4 (64) + 4 bars 7/8 (56) + 4 bars 6/8 (48) = 168 steps
        let rack_id = 2;
        let node_7_8 = 3;
        let lane_id = 4;
        let sec_7_8 = 10;
        let inst_7_8 = 11;
        let sec_6_8 = 12;
        let inst_6_8 = 13;
        let pl_id = 14;
        project.racks.push(cadence_core::mixer::Rack::voice(
            rack_id,
            "Lead",
            cadence_core::rack::RackPatch::default_synth(),
        ));
        project.nodes.push(Node::named(
            node_7_8,
            "OddRiff",
            NodeBody::Notes {
                length_steps: 28, // 2 bars of 7/8
                events: vec![NoteEvent::degree(0, 1), NoteEvent::degree(14, 5)],
            },
        ));
        let mut lane = Lane::new(lane_id, "Lead", rack_id);
        lane.placements
            .push(Placement::new(pl_id, node_7_8, 64, 56));
        project.lanes.push(lane);
        project.sections.push(Section {
            id: sec_7_8,
            name: "Bridge".into(),
            length_steps: 56, // 4 bars of 7/8
            conductor: ConductorSlots {
                time_signature: Some(TimeSignature::new(7, 8).unwrap()),
                ..ConductorSlots::default()
            },
            values: Vec::new(),
            node_overrides: Vec::new(),
            items: Vec::new(),
        });
        project.sections.push(Section {
            id: sec_6_8,
            name: "Chorus".into(),
            length_steps: 48, // 4 bars of 6/8
            conductor: ConductorSlots {
                time_signature: Some(TimeSignature::new(6, 8).unwrap()),
                ..ConductorSlots::default()
            },
            values: Vec::new(),
            node_overrides: Vec::new(),
            items: Vec::new(),
        });
        project
            .instances
            .push(SectionInstance::new(inst_7_8, sec_7_8, 64));
        project
            .instances
            .push(SectionInstance::new(inst_6_8, sec_6_8, 120));

        assert_eq!(project.arrangement_steps(), 168);
        let mut app = App::new_in_memory(project, PathBuf::from("/tmp/mixed-meter.json")).unwrap();

        // ArrangeDeckView carries exact proportional ArrangeBarView spans with meter-change badges.
        let snap = cadence_core::runtime::AudioSnapshot::default();
        let fv = app.frame_view(&snap, "");
        assert_eq!(fv.chrome.time_signature, "4/4");
        let arrange = fv
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                crate::view::DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("Arrange deck");
        assert_eq!(arrange.bars.len(), 12);
        assert_eq!(arrange.bars[0].length_steps, 16);
        assert_eq!(arrange.bars[0].meter_change.as_deref(), Some("4/4"));
        assert_eq!(arrange.bars[4].start_step, 64);
        assert_eq!(arrange.bars[4].length_steps, 14);
        assert_eq!(arrange.bars[4].steps_per_beat, 2);
        assert_eq!(arrange.bars[4].meter_change.as_deref(), Some("7/8"));
        assert_eq!(arrange.bars[8].start_step, 120);
        assert_eq!(arrange.bars[8].length_steps, 12);
        assert_eq!(arrange.bars[8].steps_per_beat, 6);
        assert_eq!(arrange.bars[8].meter_change.as_deref(), Some("6/8"));

        // Chrome at step 126 (bar 9, beat 2 of compound 6/8 = 6 steps/beat) shows 6/8 & 009.2.1.
        let snap_6_8 = cadence_core::runtime::AudioSnapshot {
            playing: true,
            absolute_step: 126,
            ..Default::default()
        };
        let fv_6_8 = app.frame_view(&snap_6_8, "");
        assert_eq!(fv_6_8.chrome.time_signature, "6/8");
        assert_eq!(fv_6_8.chrome.bar, 9);
        assert_eq!(fv_6_8.chrome.beat, 2);
        assert_eq!(fv_6_8.chrome.substep, 1);

        // Opening OddRiff (placed only in 7/8 Bridge) sets Pattern grid to 14 steps/bar, 2 steps/beat,
        // and `}` jumps by 14 steps instead of 16!
        app.apply(Action::SelectNode { node: node_7_8 }).unwrap();
        let pv = app
            .frame_view(&snap, "")
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                crate::view::DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("Pattern deck");
        assert_eq!(pv.steps_per_bar, 14);
        assert_eq!(pv.steps_per_beat, 2);
        assert_eq!(app.workspace.pattern_state().cursor, 0);
        app.apply_pointer_op(crate::PointerOp::SelectPatternStep { step: 14 })
            .unwrap();
        assert_eq!(app.workspace.pattern_state().cursor, 14);
    }
}
