//! Step & 2D polyphonic voice edits at the cursor and repeat.
//!
//! Single point of truth for visual chord/sub-step voice sorting (`0` = lowest pitch .. `N-1` =
//! highest pitch), per-voice pitch/accidental/gate/velocity/probability/retrigger editing, chord
//! stacking (`o`), single-voice deletion (`x`), and whole-step clear (`X`).
mod transform;
use super::*;
use crate::radial::NoteSculptField;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::music::{Pitch, StepCondition, DEFAULT_VELOCITY, MAX_CHORD_TONES, MAX_RETRIGGER};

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
    out.sort_by(|a, b| {
        (a.midi, a.pitch)
            .cmp(&(b.midi, b.pitch))
            .then_with(|| a.properties.offset.total_cmp(&b.properties.offset))
            .then_with(|| a.slot.sort_key().cmp(&b.slot.sort_key()))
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

/// Authored voice adjustments are quantized to hundredths of a step or unit.
fn hundredths(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteField {
    Offset,
    Sculpt(NoteSculptField),
}

impl NoteField {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Offset => "sub-step offset",
            Self::Sculpt(field) => field.label(),
        }
    }

    pub(super) fn parse(self, raw: &str) -> Result<(f32, String)> {
        match self {
            Self::Offset => {
                let value = parse_sub_step_offset(raw)?;
                Ok((value, format_sub_step_offset(value)))
            }
            Self::Sculpt(field) => {
                let value = field.parameter().parse_native(raw)?;
                Ok((value, field.display(value)))
            }
        }
    }
}

/// Exact entry stays attached to one voice, including its occurrence and
/// the scope in which the musician opened the field.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NoteTarget {
    document: crate::generation::Generation,
    tile: crate::layout::TileId,
    node: Id,
    scope: crate::layout::MaterialEditScope,
    occurrence: Option<crate::layout::MaterialOccurrence>,
    step: usize,
    voice: StepVoiceInfo,
}

impl NoteTarget {
    pub(super) fn capture(app: &App, node: Id, step: usize) -> Result<Self> {
        ensure!(
            app.selected_node() == Some(node) && app.can_edit_current_node_notes(),
            "Open a literal Notes node, Variation, or Placement scope first"
        );
        let events = app.notes_at_step_for_edit(step)?;
        let voice = app
            .selected_voice_at(step, &events)
            .context("Empty step · add a note first")?;
        let material = app.lenses().material_state();
        Ok(Self {
            document: app.document().generation(),
            tile: app.layout().focus(),
            node,
            scope: material.edit_scope,
            occurrence: material.occurrence,
            step,
            voice,
        })
    }

    pub(super) fn offset(&self) -> f32 {
        self.voice.properties.offset
    }

    pub(super) fn display(&self, field: NoteSculptField) -> String {
        field.display(field.value(self.voice.properties))
    }

    pub(in crate::controller) fn edit(
        self,
        session: crate::controller::dispatch::Dispatch<'_>,
        field: NoteField,
        value: f32,
    ) -> Result<Outcome> {
        let app = session.session();
        ensure!(
            Self::capture(app, self.node, self.step).as_ref().ok() == Some(&self),
            "The note or its edit scope changed. Reopen the field."
        );
        match field {
            NoteField::Sculpt(field) => {
                app.edit_note_field(self.step, field, NoteEdit::Sculpt { value, key: None })
            }
            NoteField::Offset => app.write_voice_offset(self.step, self.voice.slot, value, None),
        }
    }
}

#[derive(Clone, Copy)]
enum NoteEdit {
    Step {
        delta: f32,
        coalesce: bool,
    },
    Nudge {
        direction: i8,
        coarse: bool,
        key: document::CoalesceKey,
    },
    Sculpt {
        value: f32,
        key: Option<document::CoalesceKey>,
    },
}

impl NoteSculptField {
    pub(crate) fn parameter(self) -> NodeParam {
        match self {
            Self::Velocity => NodeParam::NotesVel,
            Self::Gate => NodeParam::NotesGate,
            Self::Probability => NodeParam::ChanceProb,
        }
    }

    fn value(self, properties: VoiceProperties) -> f32 {
        match self {
            Self::Velocity => properties.velocity.as_f32(),
            Self::Gate => properties.gate.as_f32(),
            Self::Probability => properties.probability,
        }
    }

    pub(crate) fn display(self, native: f32) -> String {
        match self {
            Self::Gate => NoteGate::clamped(native).to_string(),
            Self::Velocity | Self::Probability => self.parameter().format_native(native),
        }
    }

    fn nudge(self, current: f32, direction: i8, coarse: bool) -> f32 {
        // A note gate moves on the step grid. Probability is an event
        // property with a larger coarse increment than a Chance transform.
        let direction = direction.signum();
        let amount = match self {
            Self::Velocity => return self.parameter().nudge_native(current, direction, coarse),
            Self::Gate => {
                if coarse {
                    1.0
                } else {
                    0.25
                }
            }
            Self::Probability => {
                if coarse {
                    0.20
                } else {
                    0.05
                }
            }
        };
        current + f32::from(direction) * amount
    }

    fn write(self, events: &mut [NoteEvent], slot: StepVoiceSlot, native: f32) -> Result<f32> {
        ensure!(native.is_finite(), "Note adjustment must be finite");
        let (lo, hi) = self.parameter().bounds();
        let value = hundredths(native).clamp(lo, hi);
        match self {
            Self::Velocity => assign_velocity(events, slot, Velocity::new(value)?)?,
            Self::Gate => assign_gate(events, slot, NoteGate::new(value)?)?,
            Self::Probability => {
                events
                    .get_mut(slot.event_index())
                    .context("Event missing")?
                    .probability = value
            }
        }
        Ok(value)
    }
}

/// Absolute target for the voice under the pointer. All participating voices
/// receive one shared delta, bounded by the shortest and longest values.
#[derive(Clone, Copy)]
pub(crate) enum VoiceAdjustment {
    Gate(f32),
    Velocity(f32),
}

impl VoiceAdjustment {
    fn field(self) -> NoteSculptField {
        match self {
            Self::Gate(_) => NoteSculptField::Gate,
            Self::Velocity(_) => NoteSculptField::Velocity,
        }
    }
    fn value(self, properties: VoiceProperties) -> f32 {
        self.field().value(properties)
    }
    fn bounds(self) -> (f32, f32) {
        self.field().parameter().bounds()
    }
    fn delta(self, anchor: VoiceProperties) -> Result<f32> {
        let (Self::Gate(requested) | Self::Velocity(requested)) = self;
        ensure!(requested.is_finite(), "Note adjustment must be finite");
        Ok(hundredths(requested) - self.value(anchor))
    }
    fn apply(self, events: &mut [NoteEvent], voice: StepVoiceInfo, delta: f32) -> Result<()> {
        let value = self.value(voice.properties) + delta;
        match self {
            Self::Gate(_) => assign_gate(events, voice.slot, NoteGate::clamped(value)),
            Self::Velocity(_) => assign_velocity(events, voice.slot, Velocity::clamped(value)),
        }
    }
}

pub(crate) enum RhythmChange {
    Toggle,
    Clear,
}

impl crate::radial::BranchPatternPreset {
    pub(crate) fn branch(self, main: Id, kind: NodeType) -> Option<(&'static str, NodeBody)> {
        use cadence_core::material::ArpMode;
        let notes = kind == NodeType::Notes;
        let (title, op) = match self {
            Self::Variation if notes => {
                return Some((
                    "Var",
                    NodeBody::Variation {
                        base: main,
                        changes: Vec::new(),
                    },
                ))
            }
            Self::TransposeUpOctave if notes => ("+12st", TransformOp::Transpose { semitones: 12 }),
            Self::TransposeDownOctave if notes => {
                ("-12st", TransformOp::Transpose { semitones: -12 })
            }
            Self::Arp if notes => (
                "Arp",
                TransformOp::Arp {
                    mode: ArpMode::Up,
                    rate: 2,
                },
            ),
            Self::Swing if notes => ("Swing", TransformOp::Swing { amount: 0.18 }),
            Self::Ratchet if notes => ("Ratchet", TransformOp::Ratchet { count: 2 }),
            Self::Chance if notes || kind == NodeType::Rhythm => (
                "Chance",
                TransformOp::Chance {
                    probability: 0.75,
                    seed: 1,
                },
            ),
            Self::Shift => ("Shift", TransformOp::Shift { steps: 2 }),
            Self::Reverse => ("Rev", TransformOp::Reverse),
            _ => return None,
        };
        Some((
            title,
            NodeBody::Apply {
                op,
                main,
                side: Vec::new(),
                bypassed: false,
            },
        ))
    }
}

pub(crate) fn cleared_pattern_body(body: &NodeBody) -> Option<NodeBody> {
    match body {
        NodeBody::Notes {
            length_steps,
            events,
        } if !events.is_empty() => Some(NodeBody::Notes {
            length_steps: *length_steps,
            events: Vec::new(),
        }),
        NodeBody::Rhythm { steps } if steps.iter().any(|&hit| hit) => Some(NodeBody::Rhythm {
            steps: vec![false; steps.len()],
        }),
        NodeBody::Variation { base, changes } if !changes.is_empty() => Some(NodeBody::Variation {
            base: *base,
            changes: Vec::new(),
        }),
        _ => None,
    }
}

impl App {
    pub(crate) fn edit_rhythm_step(
        &mut self,
        node: Id,
        step: usize,
        change: RhythmChange,
    ) -> Result<Outcome> {
        let Some(NodeBody::Rhythm { steps }) = self.node(node).map(|n| &n.body) else {
            return Ok(Outcome::default());
        };
        ensure!(!steps.is_empty(), "Rhythm node is empty");
        let step = step % steps.len();
        let active = match change {
            RhythmChange::Toggle => !steps[step],
            RhythmChange::Clear => false,
        };
        self.suspend_follow();
        self.choose_node(Some(node));
        self.editor.workspace.pick_material(
            self.playback.project(),
            step,
            crate::workspace::MaterialPick::Step,
        );
        self.apply(Write::Step(Edit::SetRhythm { node, step, active }))
    }

    pub(crate) fn editing_kit(&self) -> Option<&RackPatch> {
        self.material_context().kit()
    }
    pub(crate) fn editing_key(&self) -> (u8, &[i8]) {
        self.editing_key_at(self.cursor())
    }

    pub(crate) fn editing_key_at(&self, step: usize) -> (u8, &[i8]) {
        self.material_context().key_at(step)
    }

    pub(crate) fn editing_time_signature(&self) -> cadence_core::music::TimeSignature {
        self.material_context().meter_at(self.cursor())
    }

    /// MIDI note corresponding to `pitch` in the active editing key.
    pub(crate) fn editing_midi_of(&self, pitch: Pitch) -> u8 {
        let (root_midi, scale) = self.editing_key();
        pitch.midi(root_midi, scale)
    }

    /// The pitch a note written on an empty step starts from: the kit's first pad when
    /// writing for a kit, the first scale degree otherwise.
    pub(crate) fn first_note_pitch(&self) -> Pitch {
        self.editing_kit()
            .and_then(RackPatch::lowest_key)
            .map_or(Pitch::degree(1), Pitch::Midi)
    }

    /// The pitch that sounds `midi` for the instrument and active key being written for:
    /// a fixed note for a kit, the nearest scale degree in `editing_key()` otherwise.
    pub(crate) fn pitch_for_midi(&self, midi: u8) -> Pitch {
        self.pitch_for_midi_at(self.cursor(), midi)
    }

    pub(crate) fn pitch_for_midi_at(&self, step: usize, midi: u8) -> Pitch {
        self.material_context().pitch_for_midi_at(step, midi)
    }
    pub(crate) fn edits_for_current_notes(&self, events: Vec<NoteEvent>) -> Result<Edit> {
        self.edits_for_notes_at_step(self.cursor(), events)
    }

    pub(crate) fn edits_for_notes_at_step(
        &self,
        step: usize,
        events: Vec<NoteEvent>,
    ) -> Result<Edit> {
        self.material_context()
            .edits_for_notes_at_step(step, events)
    }

    pub(crate) fn current_notes(&self) -> Result<Vec<NoteEvent>> {
        self.notes_at_step_for_edit(self.cursor())
    }

    pub(crate) fn notes_at_step_for_edit(&self, step: usize) -> Result<Vec<NoteEvent>> {
        self.material_context().notes_at(step)
    }

    pub(crate) fn can_edit_current_node_notes(&self) -> bool {
        self.material_context().can_edit_current_node_notes()
    }

    pub(crate) fn clamp_note_voice(&mut self) {
        self.apply(crate::Cursor::Voice(self.note_voice()));
    }

    fn selected_voice_at(&self, step: usize, events: &[NoteEvent]) -> Option<StepVoiceInfo> {
        let (root, scale) = self.editing_key_at(step);
        let voices = step_voices_sorted_in_key(root, scale, events);
        voices
            .get(self.note_voice().min(voices.len().saturating_sub(1)))
            .copied()
    }

    fn selected_slot_in(&self, events: &[NoteEvent]) -> Option<StepVoiceSlot> {
        self.selected_voice_at(self.cursor(), events)
            .map(|v| v.slot)
    }

    pub(crate) fn retrack_slot(&mut self, events: &[NoteEvent], slot: StepVoiceSlot) {
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let voices = step_voices_sorted_in_key(root_midi, scale, events);
        if let Some(pos) = voices.iter().position(|v| v.slot == slot) {
            self.apply(crate::Cursor::Voice(pos));
        } else {
            self.apply(crate::Cursor::Voice(
                self.note_voice().min(voices.len().saturating_sub(1)),
            ));
        }
        if let Some(readout) = format_voice_readout(&voices, self.note_voice(), prefers_flats) {
            self.set_status(format!("Step {} · {readout}", self.cursor() + 1));
        }
    }

    /// Delete ONLY the selected voice at `self.cursor()` (`x`).
    /// If an event's root is deleted and chord tones remain, promotes the next chord tone cleanly.
    pub(crate) fn delete_selected_voice(&mut self) -> Result<Outcome> {
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.apply(crate::Cursor::Voice(0));
            self.set_status(format!("Step {} is already empty", self.cursor() + 1));
            return Ok(Outcome::default());
        }
        let Some(slot) = self.selected_slot_in(&events) else {
            return Ok(Outcome::default());
        };
        remove_voice_slot(&mut events, slot);
        let edit = self.edits_for_current_notes(events.clone())?;
        let out = self.apply(Write::Step(edit))?;
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        self.apply(crate::Cursor::Voice(
            self.note_voice().min(voices.len().saturating_sub(1)),
        ));
        self.set_status(
            format_voice_readout(&voices, self.note_voice(), prefers_flats).map_or_else(
                || format!("Step {} cleared", self.cursor() + 1),
                |r| format!("Deleted voice · {r}"),
            ),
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
        let step_u32 = self.cursor() as u32;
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
        let mut out = self.apply(Write::Step(edit))?;
        out.merge(self.apply(crate::AuditionRequest::EditedNote {
            midi: new_midi,
            velocity: new_vel,
        })?);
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
        let label = format!("Edited step {}", self.cursor() + 1);
        self.apply(Write::Gesture(vec![edit], label, key, coalesce))
    }

    fn commit_step_coalesced(&mut self, events: Vec<NoteEvent>, coalesce: bool) -> Result<Outcome> {
        let node = self.selected_node().unwrap_or(0);
        self.commit_step_coalesced_with_key(
            events,
            document::CoalesceKey::NodeStep {
                node,
                scope: self.scope(),
                step: self.cursor(),
            },
            coalesce,
        )
    }

    /// Cycle step trigger condition on a literal Notes or Variation node step.
    pub(crate) fn cycle_step_condition(&mut self, delta: i8) -> Result<Outcome> {
        ensure!(
            self.scope() == EditScope::Definition,
            "Step conditions apply to node definitions"
        );
        let mut events = self.current_notes()?;
        if events.is_empty() {
            self.set_status("Empty step · add a note first");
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
        let out = self.apply(Write::Step(edit))?;
        self.set_status(format!(
            "Step {} condition → {cond_label}",
            self.cursor() + 1
        ));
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
            self.set_status("Empty step · add a note first");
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
            self.set_status("Empty step · add a note first");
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
        let out = self.apply(Write::Step(edit))?;
        self.retrack_slot(&events, slot);
        Ok(out)
    }

    /// Re-inherit the focused step from the underlying node (`Backspace` in `EditScope::Placement`
    /// or on a `NodeBody::Variation` in `EditScope::Definition`).
    pub(crate) fn clear_placement_step_exception(&mut self) -> Result<Outcome> {
        if let EditScope::Placement(placement_id) = self.scope() {
            let (_, place) = self.placement(placement_id).context("Placement missing")?;
            let step = self.cursor() as u32;
            if !place.exceptions.iter().any(|e| e.step == step) {
                self.set_status(format!(
                    "Step {} already inherits from node definition",
                    self.cursor() + 1
                ));
                return Ok(Outcome::default());
            }
            let out = self.apply(Write::Step(Edit::SetException {
                placement: placement_id,
                step,
                events: None,
            }))?;
            self.set_status(format!(
                "Re-inherited step {} from node definition",
                self.cursor() + 1
            ));
            return Ok(out);
        }
        if let Some(node_id) = self.selected_node() {
            if let Some(Node {
                body: NodeBody::Variation { changes, .. },
                ..
            }) = self.node(node_id)
            {
                let step = self.cursor() as u32;
                if !changes.iter().any(|c| c.step == step) {
                    self.set_status(format!(
                        "Step {} already follows base node",
                        self.cursor() + 1
                    ));
                    return Ok(Outcome::default());
                }
                let out = self.apply(Write::Step(Edit::SetVariationStep {
                    node: node_id,
                    step,
                    events: None,
                }))?;
                self.set_status(format!(
                    "Reverted variation step {} to base node",
                    self.cursor() + 1
                ));
                return Ok(out);
            }
        }
        Ok(Outcome::default())
    }

    pub(crate) fn edit_selected_voice_gate(
        &mut self,
        delta_steps: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.edit_note_field(
            self.cursor(),
            NoteSculptField::Gate,
            NoteEdit::Step {
                delta: delta_steps,
                coalesce,
            },
        )
    }

    pub(crate) fn edit_selected_voice_velocity(
        &mut self,
        delta: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.edit_note_field(
            self.cursor(),
            NoteSculptField::Velocity,
            NoteEdit::Step { delta, coalesce },
        )
    }

    pub(crate) fn read_note_sculpt_field(
        &self,
        node_id: Id,
        step: usize,
        field: NoteSculptField,
    ) -> Option<(f32, f32, String)> {
        let NodeValue::Notes(events) = self.value_of(Some(node_id), self.scope(), step).ok()?
        else {
            return None;
        };
        let voice = self.selected_voice_at(step, &events)?;
        let param = field.parameter();
        let value = field.value(voice.properties);
        Some((
            param.normalize(value),
            param.normalize(param.default_native()),
            field.display(value),
        ))
    }

    fn edit_note_field(
        &mut self,
        step: usize,
        field: NoteSculptField,
        edit: NoteEdit,
    ) -> Result<Outcome> {
        ensure!(
            step < self.current_length(),
            "Note step is no longer available"
        );
        let mut events = self.notes_at_step_for_edit(step)?;
        let Some(voice) = self.selected_voice_at(step, &events) else {
            self.set_status("Empty step · add a note first");
            return Ok(Outcome::default());
        };
        let current = field.value(voice.properties);
        let next = match edit {
            NoteEdit::Step { delta, .. } => current + delta,
            NoteEdit::Sculpt { value, .. } => value,
            NoteEdit::Nudge {
                direction, coarse, ..
            } => field.nudge(current, direction, coarse),
        };
        let written = field.write(&mut events, voice.slot, next)?;
        self.apply(crate::Cursor::Step(step));
        let out = match edit {
            NoteEdit::Step { coalesce, .. } => {
                self.commit_step_coalesced(events.clone(), coalesce)?
            }
            NoteEdit::Nudge { key, .. } | NoteEdit::Sculpt { key: Some(key), .. } => {
                self.commit_step_coalesced_with_key(events.clone(), key, true)?
            }
            NoteEdit::Sculpt { key: None, .. } => {
                let edit = self.edits_for_current_notes(events.clone())?;
                self.apply(Write::Step(edit))?
            }
        };
        self.retrack_slot(&events, voice.slot);
        if !matches!(edit, NoteEdit::Step { .. }) {
            self.set_status(format!(
                "Step {} · {} → {}",
                step + 1,
                field.label(),
                field.display(written)
            ));
        }
        Ok(out)
    }

    pub(crate) fn set_note_sculpt_field_native_with_key(
        &mut self,
        step: usize,
        field: NoteSculptField,
        native: f32,
        key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        self.edit_note_field(step, field, NoteEdit::Sculpt { value: native, key })
    }

    pub(crate) fn nudge_note_sculpt_field(
        &mut self,
        node_id: Id,
        step: usize,
        field: NoteSculptField,
        direction: i8,
        coarse: bool,
    ) -> Result<Outcome> {
        let key = document::CoalesceKey::NoteSculpt {
            node: node_id,
            scope: self.scope(),
            step,
            field,
        };
        self.edit_note_field(
            step,
            field,
            NoteEdit::Nudge {
                direction,
                coarse,
                key,
            },
        )
    }

    pub(crate) fn reset_note_sculpt_field(
        &mut self,
        step: usize,
        field: NoteSculptField,
    ) -> Result<Outcome> {
        self.set_note_sculpt_field_native_with_key(
            step,
            field,
            field.parameter().default_native(),
            None,
        )
    }

    pub(crate) fn set_note_sculpt_field_norm(
        &mut self,
        step: usize,
        field: NoteSculptField,
        norm: f32,
        key: document::CoalesceKey,
    ) -> Result<Outcome> {
        ensure!(norm.is_finite(), "Note adjustment must be finite");
        self.set_note_sculpt_field_native_with_key(
            step,
            field,
            field.parameter().denormalize(norm),
            Some(key),
        )
    }

    /// Select an existing voice at `(step, midi)` (auditioning it) or insert/stack a new voice
    /// on `step` with `DEFAULT_VELOCITY` and `DEFAULT_GATE`.
    pub(crate) fn select_or_insert_step_note(&mut self, step: usize, midi: u8) -> Result<Outcome> {
        self.suspend_follow();
        self.apply(crate::Cursor::Step(step));
        if !self.can_edit_current_node_notes() {
            self.clamp_note_voice();
            self.set_status("Derived material is read-only · open a source or freeze to edit");
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if let Some(pos) = voices.iter().position(|v| v.midi == midi) {
            self.apply(crate::Cursor::Voice(pos));
            let vel = voices[pos].properties.velocity.as_f32();
            if let Some(readout) = format_voice_readout(&voices, pos, prefers_flats) {
                self.set_status(format!("Step {} · {readout}", self.cursor() + 1));
            }
            let mut out = Outcome::default();
            out.merge(self.apply(crate::AuditionRequest::EditedNote {
                midi,
                velocity: vel,
            })?);
            return Ok(out);
        }
        let pitch = self.pitch_for_midi(midi);
        let step_u32 = self.cursor() as u32;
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
        let mut out = self.apply(Write::Step(edit))?;
        out.merge(self.apply(crate::AuditionRequest::EditedNote {
            midi,
            velocity: DEFAULT_VELOCITY,
        })?);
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
        self.apply(crate::Cursor::Step(step));
        if !self.can_edit_current_node_notes() {
            self.clamp_note_voice();
            self.set_status("Derived material is read-only · open a source or freeze to edit");
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if let Some(existing) = voices.iter().find(|v| v.midi == midi) {
            assign_gate(
                &mut events,
                existing.slot,
                NoteGate::clamped(hundredths(clamped_gate.as_f32())),
            )?;
            let out = self.commit_step_coalesced_with_key(events.clone(), key, true)?;
            self.retrack_slot(&events, existing.slot);
            return Ok(out);
        }
        let pitch = self.pitch_for_midi(midi);
        let step_u32 = self.cursor() as u32;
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
        out.merge(self.apply(crate::AuditionRequest::EditedNote {
            midi,
            velocity: DEFAULT_VELOCITY,
        })?);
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

        let period = self.project().time_signature_at(0).steps_per_bar().max(1) as u32;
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
            self.project().nodes.iter().filter_map(Node::name_str),
        );
        let out = self.apply(Request::CreateInTile {
            name: name.clone(),
            body,
            tile,
        })?;
        self.set_status(format!("Created '{name}'"));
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
        let has_multi = self.editor.workspace.pattern_selection().node_id == Some(node_id)
            && !self
                .editor
                .workspace
                .pattern_selection()
                .selected_notes
                .is_empty();
        let step_has_notes = events.iter().any(|ev| ev.step as usize == step);

        let mut changed = 0usize;
        for ev in &mut events {
            let selected = if has_multi {
                let midi = self.editing_midi_of(ev.pitch);
                self.editor
                    .workspace
                    .pattern_selection()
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
            self.set_status("Notes are already quantized to grid");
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
        let out = self.apply(Write::Project(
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
        ))?;
        self.set_status(label);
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
        let parent_name = self
            .node(node_id)
            .context("Source pattern missing")?
            .display_name();
        let (suffix, body) = preset
            .branch(node_id, self.project().node_type(node_id)?)
            .context("Branch is unavailable for this source type")?;
        let name = format!("{parent_name} · {suffix}");
        let out = self.apply(Request::CreateInTile {
            name: name.clone(),
            body,
            tile,
        })?;
        self.set_status(format!("Branched {name} from {parent_name}"));
        Ok(out)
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
            .layout()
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
        let id = self.document().fresh_ids(1)?[0];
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
                    let copy = self.document().fresh_ids(2)?[1];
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
                self.document().inherit_material_drivers(&mut edits)?;
                edits
            }
        };
        let out = self.apply(Write::Project(edits, format!("Added stage {name}")))?;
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
            .layout()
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
                let id = self.document().fresh_ids(1)?[0];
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
                self.document().inherit_material_drivers(&mut edits)?;
                let out = self.apply(Write::Project(edits, format!("Forked {name}")))?;
                self.select_material_stage_in_tile(tile, id, None, false)?;
                Ok(out)
            }
            MaterialEditScope::SharedSource | MaterialEditScope::PlacementLocal(_) => {
                self.apply(Request::ForkInTile {
                    source: node_id,
                    tile,
                })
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
            .layout()
            .deck(tile)
            .map(|d| d.state.material.edit_scope)
            .unwrap_or_default();
        let out = match edit_scope {
            MaterialEditScope::ThisVisit(inst_id) => {
                self.apply(Action::SetInstanceNodeOverride {
                    instance: inst_id,
                    target: authored_node,
                    replacement: None,
                })?
            }
            MaterialEditScope::SharedSection(sec_id) => {
                self.apply(Action::SetSectionNodeOverride {
                    section: sec_id,
                    target: authored_node,
                    replacement: None,
                })?
            }
            _ => Outcome::default(),
        };
        if self.node(authored_node).is_some() {
            self.select_material_stage_in_tile(tile, authored_node, None, false)?;
        }
        Ok(out)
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
        let out = self.apply(Write::Step(Edit::PutNode { node }))?;
        self.set_status(format!("Arp mode → {next_label}"));
        Ok(out)
    }

    /// Clear authored notes, hits or step overrides. A curve must retain a point.
    pub(crate) fn clear_pattern_node(&mut self, node_id: Id) -> Result<Outcome> {
        let Some(source) = self.node(node_id) else {
            return Ok(Outcome::default());
        };
        let Some(body) = cleared_pattern_body(&source.body) else {
            self.set_status("No authored notes, hits or overrides to clear");
            return Ok(Outcome::default());
        };
        let name = source.display_name();
        let node = Node {
            body,
            ..source.clone()
        };
        let out = self.apply(Write::Step(Edit::PutNode { node }))?;
        self.clear_pattern_multi_selection();
        self.set_status(format!("Cleared {name}"));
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
            self.set_status(format!(
                "No notes on {} to clear",
                cadence_core::music::note_name_in_key(midi, prefers_flats)
            ));
            return Ok(Outcome::default());
        }
        *events = next_events;
        let out = self.apply(Write::Step(Edit::PutNode { node }))?;
        self.clamp_note_voice();
        self.clear_pattern_multi_selection();
        self.set_status(format!(
            "Cleared {removed} {} note{}",
            cadence_core::music::note_name_in_key(midi, prefers_flats),
            if removed == 1 { "" } else { "s" }
        ));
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
        self.apply(crate::Cursor::Step(step));
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if voices.get(voice).is_none_or(|v| v.midi != midi) {
            return Ok(Outcome::default());
        }
        self.apply(crate::Cursor::Voice(voice));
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
                if !self.input().drag().is_active()
                    || self.input().drag().edits_committed() == 0
                    || self.cursor() != step
                {
                    return Ok(Outcome::default());
                }
                (step, self.note_voice(), midi)
            }
        };
        let max_step = self.current_length().saturating_sub(1);
        if src_step > max_step {
            return Ok(Outcome::default());
        }
        let dst_step = to_step.min(max_step);
        let to_midi = to_midi.min(127);
        if src_step == dst_step && from_midi == to_midi {
            self.apply(crate::Cursor::Note {
                step: dst_step,
                voice: from_voice,
            });
            return Ok(Outcome::default());
        }

        let mut src_events = self.notes_at_step_for_edit(src_step)?;
        let (root_midi, scale) = self.editing_key_at(src_step);
        let src_voices = step_voices_sorted_in_key(root_midi, scale, &src_events);
        let Some(&src_voice) = src_voices.get(from_voice).filter(|v| v.midi == from_midi) else {
            return Ok(Outcome::default());
        };
        let new_pitch = self.pitch_for_midi_at(dst_step, to_midi);
        let (dst_root, dst_scale) = self.editing_key_at(dst_step);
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
            let dst_voices = step_voices_sorted_in_key(root_midi, scale, &src_events);
            let edit = self.edits_for_notes_at_step(dst_step, src_events)?;
            let prefers_flats = cadence_core::music::key_prefers_flats(root_midi, scale);
            let mut out = match coalesce_key {
                Some(key) => self.apply(Write::Gesture(
                    vec![edit],
                    format!(
                        "Note → {}",
                        cadence_core::music::note_name_in_key(to_midi, prefers_flats)
                    ),
                    key,
                    true,
                ))?,
                None => self.apply(Write::Step(edit))?,
            };
            out.merge(self.apply(crate::AuditionRequest::EditedNote {
                midi: to_midi,
                velocity,
            })?);
            self.apply(crate::Cursor::Note {
                step: dst_step,
                voice: dst_voices.iter().position(is_moved_voice).unwrap_or(0),
            });
            return Ok(out);
        }

        let mut dst_events = self.notes_at_step_for_edit(dst_step)?;
        // Different fractional onsets can share a pitch. A collision at the
        // same onset keeps both the stationary and the captured voice intact.
        if !duplicate
            && dst_events.iter().any(|event| {
                event.offset == src_voice.properties.offset
                    && event_contains_midi(event, dst_root, dst_scale, to_midi)
            })
        {
            return Ok(Outcome::default());
        }
        insert_voice_into_step_events(
            dst_root,
            dst_scale,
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
        let updated_voices = step_voices_sorted_in_key(dst_root, dst_scale, &dst_events);
        edits.push(self.edits_for_notes_at_step(dst_step, dst_events)?);
        let prefers_flats = cadence_core::music::key_prefers_flats(dst_root, dst_scale);
        let note_lbl = cadence_core::music::note_name_in_key(to_midi, prefers_flats);
        let label = if duplicate {
            format!("Duplicated note → step {} · {note_lbl}", dst_step + 1)
        } else {
            format!("Moved note → step {} · {note_lbl}", dst_step + 1)
        };
        let mut out = match coalesce_key {
            Some(key) => self.apply(Write::Gesture(edits, label, key, true))?,
            None => self.apply(Write::Material(edits, label))?,
        };
        out.merge(self.apply(crate::AuditionRequest::EditedNote {
            midi: to_midi,
            velocity,
        })?);
        self.apply(crate::Cursor::Note {
            step: dst_step,
            voice: updated_voices.iter().position(is_moved_voice).unwrap_or(0),
        });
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
        let selection = self.editor.workspace.pattern_selection();
        let grouped = selection.matches_context(self.selected_node(), self.scope())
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
        self.apply(crate::Cursor::Note { step, voice });
        let selection = grouped.then(|| self.editor.workspace.pattern_selection().clone());
        let label = match adjustment {
            VoiceAdjustment::Gate(_) => "Resized",
            VoiceAdjustment::Velocity(_) => "Adjusted velocity on",
        };
        let out = self.apply(Write::Gesture(
            edits,
            format!("{label} {count} note{}", if count == 1 { "" } else { "s" }),
            key,
            true,
        ))?;
        if let Some(selection) = selection {
            self.editor.workspace.retain_drag_selection(selection);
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
        let Some(node_id) = self.selected_node() else {
            return Ok(Outcome::default());
        };
        let Some((unit, period)) = self.node(node_id).and_then(|n| match &n.body {
            NodeBody::Values { unit, period, .. } => Some((*unit, *period as usize)),
            _ => None,
        }) else {
            return Ok(Outcome::default());
        };
        let step = index.min(period.saturating_sub(1));
        self.apply(crate::Cursor::Step(step));
        let clamped = match unit {
            ValueUnit::Normalized => value.clamp(0.0, 1.0),
            ValueUnit::Degrees => value.round().clamp(
                f32::from(*material::DEGREE_OFFSET.start()),
                f32::from(*material::DEGREE_OFFSET.end()),
            ),
        };
        let label = format!("Step {} value → {clamped:.2}", step + 1);
        self.apply(Write::Gesture(
            vec![Edit::SetValue {
                node: node_id,
                step: step as u32,
                value: Some(clamped),
            }],
            label,
            key,
            true,
        ))
    }

    pub(crate) fn apply_pattern_quick_transform(
        &mut self,
        node: Id,
        op: crate::radial::PatternQuickTransform,
    ) -> Result<Outcome> {
        match op.prepare(self.project(), node, self.editing_key())? {
            transform::Change::Wrap(op) => self.apply(Action::Wrap {
                site: ChainSite::Node(node),
                transform: op,
                side: Vec::new(),
                name: None,
            }),
            transform::Change::Replace { node, label } => {
                let out = self.apply(Write::Material(vec![Edit::PutNode { node }], label))?;
                if matches!(op, crate::radial::PatternQuickTransform::HalveLength) {
                    self.apply(crate::Cursor::Note {
                        step: self.cursor(),
                        voice: 0,
                    });
                }
                Ok(out)
            }
        }
    }

    /// Shift the focused note event's sub-step micro-timing offset (`(`/`)` musical grid snap,
    /// `n`/`N` fine ±0.05 step), preserving focus on the moved sub-step event.
    pub(crate) fn edit_selected_voice_offset(
        &mut self,
        direction: i8,
        grid: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let events = self.current_notes()?;
        if events.is_empty() {
            self.set_status("Empty step · add a note first");
            return Ok(Outcome::default());
        }
        let slot = self.selected_slot_in(&events).context("Voice missing")?;
        let idx = slot.event_index();
        let cur = events[idx].offset;
        let next = if grid {
            const EPS: f32 = 1e-3;
            if direction > 0 {
                SUB_STEP_GRID
                    .iter()
                    .copied()
                    .find(|&pos| pos > cur + EPS)
                    .unwrap_or(SUB_STEP_GRID[SUB_STEP_GRID.len() - 1])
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
        self.write_voice_offset(self.cursor(), slot, next, Some(coalesce))
    }

    fn write_voice_offset(
        &mut self,
        step: usize,
        slot: StepVoiceSlot,
        offset: f32,
        gesture: Option<bool>,
    ) -> Result<Outcome> {
        let mut events = self.notes_at_step_for_edit(step)?;
        let event = events
            .get_mut(slot.event_index())
            .context("Voice missing")?;
        event.offset = (offset * 10_000.0).round() / 10_000.0;
        let out = match gesture {
            Some(coalesce) => self.commit_step_coalesced(events.clone(), coalesce)?,
            None => {
                let edit = self.edits_for_notes_at_step(step, events.clone())?;
                self.apply(Write::Step(edit))?
            }
        };
        self.apply(crate::Cursor::Step(step));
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
            self.set_status(format!(
                "{} · {} is at its limit",
                node_obj.display_name(),
                body.summary()
            ));
            return Ok(Outcome::default());
        }
        let label = format!("{} · {}", node_obj.display_name(), body.summary());
        self.apply(Write::Gesture(
            vec![Edit::PutNode {
                node: Node { body, ..node_obj },
            }],
            label,
            document::CoalesceKey::NodeParameter(node),
            coalesce,
        ))
    }

    /// Toggle rest/active state on the current step (`m` on Notes, or rhythm hit / clear value).
    pub(crate) fn toggle_material(&mut self) -> Result<Outcome> {
        let id = self.selected_node().context("Select material")?;
        match &self.node(id).context("Node missing")?.body {
            NodeBody::Rhythm { .. } => {
                self.edit_rhythm_step(id, self.cursor(), RhythmChange::Toggle)
            }
            NodeBody::Values { .. } => self.apply(Write::Step(Edit::SetValue {
                node: id,
                step: self.cursor() as u32,
                value: None,
            })),
            _ => {
                let events = self.current_notes()?;
                let next = if events.is_empty() {
                    vec![NoteEvent::note(
                        self.cursor() as u32,
                        self.first_note_pitch(),
                    )]
                } else {
                    Vec::new()
                };
                let edit = self.edits_for_current_notes(next)?;
                let out = self.apply(Write::Step(edit))?;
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
        app.set_scope(EditScope::Definition);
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
        app.select_lane(Some(lane_id));
        app.set_selected_rack(RackRef::Rack(rack_id));
        app.choose_node(Some(node_id));
        app.set_selected_placement(Some(pl_id));
        app.apply(crate::Cursor::Score(None, 16));

        // In Definition scope tied to the Chorus placement, editing_key resolves G major (67).
        assert_eq!(app.editing_key(), (67, g_major.as_slice()));
        // Typing G4 (MIDI 67) spells as degree 1 of G major (not degree 5 of C major).
        assert_eq!(app.pitch_for_midi(67), Pitch::degree(1));
        assert_eq!(app.editing_midi_of(Pitch::degree(1)), 67);

        // In Placement exception scope, painting G4 (MIDI 67) writes a degree-1 exception.
        app.set_scope(EditScope::Placement(pl_id));
        app.apply(crate::Cursor::Step(0));
        app.apply_pointer_op(crate::pointer::DragOp::PaintPatternNote {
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
        app.select_lane(Some(lane_id));
        app.set_selected_rack(RackRef::Rack(rack_id));
        app.choose_node(Some(var_id));
        app.set_scope(EditScope::Definition);
        app.apply(crate::Cursor::Step(0));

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
        assert_eq!(app.cursor(), 0);

        app.apply(StudioCommand::GoDeck(crate::layout::DeckKind::Pattern))
            .unwrap();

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
        app.apply_pointer_op(crate::pointer::MaterialOp::SelectPatternNote { step: 0, voice: 1 })
            .unwrap();
        let foc = focused_offsets(&app);
        assert_eq!(foc.len(), 1);
        assert!((foc[0] - 0.5).abs() < 1e-4);

        app.press_keys(["q", "s", "e"]).unwrap();
        assert!((app.current_notes().unwrap()[1].offset - 0.55).abs() < 1e-2);

        app.apply_pointer_op(crate::pointer::MaterialOp::SelectPatternNote { step: 0, voice: 0 })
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

        // An exact fractional offset is a single undoable edit.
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
        assert_eq!(app.cursor(), 0);
        app.apply_pointer_op(crate::pointer::MaterialOp::SelectPatternStep { step: 14 })
            .unwrap();
        assert_eq!(app.cursor(), 14);
    }
}
