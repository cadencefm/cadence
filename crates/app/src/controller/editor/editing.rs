//! Voice ordering, pitch, gate and trigger properties shared by the editor and musical plans.
pub(in crate::controller) mod transform;
use super::*;
use crate::radial::NoteSculptField;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::music::{NoteEventSpec, Pitch, StepCondition, MAX_CHORD_TONES};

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

    pub(in crate::controller) fn event_index(self) -> usize {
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
        self.offset == event.offset()
            && self.condition == event.condition
            && self.probability == event.probability()
            && self.retrigger == event.retrigger()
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
            offset: ev.offset(),
            velocity: ev.velocity,
            gate: ev.gate,
            condition: ev.condition,
            probability: ev.probability(),
            retrigger: ev.retrigger(),
        };
        out.push(StepVoiceInfo {
            slot: StepVoiceSlot::Event(ev_idx),
            pitch: ev.pitch,
            midi: ev.pitch.midi(root_midi, scale),
            properties,
        });
        for (tone_idx, tone) in ev.chord().iter().enumerate() {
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
        StepVoiceSlot::Chord { event, tone } if event < events.len() => {
            events[event].remove_chord_tone(tone);
        }
        StepVoiceSlot::Event(idx) if idx < events.len() && !promote_chord(&mut events[idx]) => {
            events.remove(idx);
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
    let mut removed = step_voices_sorted_in_key(root_midi, scale, events);
    removed.retain(|voice| midis.contains(&voice.midi));
    if !removed.is_empty() {
        events.retain_mut(|event| {
            retain_pitches(event, |pitch| {
                !midis.contains(&pitch.midi(root_midi, scale))
            })
        });
    }
    removed
}

/// Keep the surviving voices on their original trigger, including a new root if needed.
pub(in crate::controller) fn retain_pitches(
    event: &mut NoteEvent,
    mut keep: impl FnMut(Pitch) -> bool,
) -> bool {
    event.retain_chord_tones(|tone| keep(tone.pitch));
    keep(event.pitch) || promote_chord(event)
}

fn promote_chord(event: &mut NoteEvent) -> bool {
    let Some(promoted) = event.remove_chord_tone(0) else {
        return false;
    };
    event.pitch = promoted.pitch;
    event.velocity = promoted.velocity;
    event.gate = promoted.gate;
    true
}

pub(crate) fn event_contains_midi(event: &NoteEvent, root: u8, scale: &[i8], midi: u8) -> bool {
    event.pitch.midi(root, scale) == midi
        || event
            .chord()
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
) -> Result<u8> {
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
            return Ok(midi);
        }
        if event.chord().len() < MAX_CHORD_TONES && available.is_none() {
            available = Some(event);
        }
    }
    if let Some(event) = available {
        event.push_chord_tone(ChordTone {
            pitch,
            velocity,
            gate,
        })?;
    } else {
        events.push(NoteEvent::from_spec(NoteEventSpec {
            step: dst_step as u32,
            offset,
            pitch,
            velocity,
            gate,
            condition,
            probability,
            retrigger,
            chord: Vec::new(),
        })?);
    }
    Ok(midi)
}

/// The pitch of the voice at `slot`, to change in place.
pub(in crate::controller) fn voice_pitch_mut(
    events: &mut [NoteEvent],
    slot: StepVoiceSlot,
) -> Option<&mut Pitch> {
    match slot {
        StepVoiceSlot::Event(i) => events.get_mut(i).map(|ev| &mut ev.pitch),
        StepVoiceSlot::Chord { event, tone } => events
            .get_mut(event)
            .and_then(|ev| ev.chord_tones_mut().get_mut(tone))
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
                .and_then(|ev| ev.chord_tones_mut().get_mut(tone))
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
                .and_then(|ev| ev.chord_tones_mut().get_mut(tone))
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
    pub(super) fn capture(
        doc: &Document,
        workspace: &workspace::Workspace,
        node: Id,
        step: usize,
    ) -> Result<Self> {
        let context = workspace.material_context(doc.project());
        ensure!(
            workspace.selection().node() == Some(node) && context.can_edit_current_node_notes(),
            "Open a literal Notes node, Variation, or Placement scope first"
        );
        ensure!(step < context.length(), "Note step is no longer available");
        let voice = context
            .checked_voices_at(step)?
            .get(workspace.pattern_state().position.voice())
            .copied()
            .context("Select a voice on this step")?;
        let material = workspace.material_state();
        Ok(Self {
            document: doc.generation(),
            tile: workspace.layout().focus(),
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

    /// An exact field can only propose an edit to its original musical voice.
    pub(in crate::controller) fn plan(
        &self,
        doc: &Document,
        workspace: &workspace::Workspace,
        field: NoteField,
        value: f32,
    ) -> Result<Edit> {
        let current = Self::capture(doc, workspace, self.node, self.step)?;
        ensure!(
            current == *self,
            "The note or its edit scope changed. Reopen the field."
        );
        let context = workspace.material_context(doc.project());
        let mut events = context.notes_at(self.step)?;
        match field {
            NoteField::Sculpt(field) => {
                field.write(&mut events, self.voice.slot, value)?;
            }
            NoteField::Offset => {
                events
                    .get_mut(self.voice.slot.event_index())
                    .context("Event missing")?
                    .set_offset(value)?;
            }
        }
        context.edits_for_notes_at_step(self.step, events)
    }
}

pub(crate) enum NoteEdit {
    Step { delta: f32, repeat: bool },
    Nudge { direction: i8, coarse: bool },
    Position(f32),
    Reset,
}

pub(crate) enum StepEdit {
    Rhythm(RhythmChange),
    Stack,
    Inherit,
    Toggle,
    Voice(VoiceEdit),
}

pub(crate) enum VoiceEdit {
    Sculpt(NoteSculptField, NoteEdit),
    Condition(i8),
    Retrigger(i8),
    Offset {
        direction: i8,
        grid: bool,
        repeat: bool,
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

    pub(in crate::controller) fn value(self, properties: VoiceProperties) -> f32 {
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

    pub(in crate::controller) fn nudge(self, current: f32, direction: i8, coarse: bool) -> f32 {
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

    pub(in crate::controller) fn write(
        self,
        events: &mut [NoteEvent],
        slot: StepVoiceSlot,
        native: f32,
    ) -> Result<f32> {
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
                    .set_probability(value)?;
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
    pub(in crate::controller) fn value(self, properties: VoiceProperties) -> f32 {
        self.field().value(properties)
    }
    pub(in crate::controller) fn bounds(self) -> (f32, f32) {
        self.field().parameter().bounds()
    }
    pub(in crate::controller) fn delta(self, anchor: VoiceProperties) -> Result<f32> {
        let (Self::Gate(requested) | Self::Velocity(requested)) = self;
        ensure!(requested.is_finite(), "Note adjustment must be finite");
        Ok(hundredths(requested) - self.value(anchor))
    }
    pub(in crate::controller) fn apply(
        self,
        events: &mut [NoteEvent],
        voice: StepVoiceInfo,
        delta: f32,
    ) -> Result<()> {
        let value = self.value(voice.properties) + delta;
        self.field().write(events, voice.slot, value).map(|_| ())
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

impl workspace::MaterialContext<'_> {
    pub(crate) fn first_note_pitch(&self) -> Pitch {
        self.kit()
            .and_then(RackPatch::lowest_key)
            .map_or(Pitch::degree(1), Pitch::Midi)
    }
}

impl NoteSculptField {
    /// Display the same voice an exact edit would target.
    pub(crate) fn read(
        self,
        doc: &Document,
        workspace: &workspace::Workspace,
        node: Id,
        step: usize,
    ) -> Option<(f32, f32, String)> {
        let target = NoteTarget::capture(doc, workspace, node, step).ok()?;
        let param = self.parameter();
        let value = self.value(target.voice.properties);
        Some((
            param.normalize(value),
            param.normalize(param.default_native()),
            self.display(value),
        ))
    }
}

pub(in crate::controller) fn nudge_offset(cur: f32, direction: i8, grid: bool) -> f32 {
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
    (next * 10_000.0).round() / 10_000.0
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

pub(crate) enum StageEdit {
    Side {
        tile: layout::TileId,
        node: Id,
        slot: usize,
        expected: Id,
        with: Id,
    },
    Root {
        tile: Option<layout::TileId>,
        kind: radial::RootMaterialKind,
    },
    Branch {
        tile: Option<layout::TileId>,
        node: Id,
        preset: radial::BranchPatternPreset,
    },
    Insert {
        tile: layout::TileId,
        name: String,
        body: NodeBody,
    },
    Fork {
        tile: layout::TileId,
        node: Id,
    },
    Inherit {
        tile: layout::TileId,
        node: Id,
    },
    Transform {
        node: Id,
        op: radial::PatternQuickTransform,
    },
    Quantize {
        node: Id,
        step: usize,
        mode: radial::QuantizeMode,
    },
    Interpolation(Id, Option<cadence_core::params::ValueMode>),
    Mode(Id),
    Clear(Id),
    ClearPitch {
        node: Id,
        midi: u8,
    },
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
            .unwrap()
            .with_probability(0.4)
            .unwrap()
            .with_condition(StepCondition::new(2, 3).unwrap())
            .with_retrigger(2)
            .unwrap()
            .with_chord(vec![tone])
            .unwrap();
        let other = NoteEvent::midi(1, 60)
            .with_offset(0.5)
            .unwrap()
            .with_probability(0.4)
            .unwrap()
            .with_retrigger(2)
            .unwrap();
        let id = project.nodes[0].id;
        let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
            panic!("expected motif")
        };
        *events = vec![source.clone(), other.clone()];
        let mut app = App::new_in_memory(project, PathBuf::from("voices.json")).unwrap();
        app.view(crate::ViewOp::SelectNode { node: id }).unwrap();
        assert_eq!(
            app.editor().workspace().pattern_scope(),
            EditScope::Definition
        );
        app.pointer_material(crate::pointer::MaterialOp::DuplicatePatternNote {
            from: crate::pointer::PatternNoteSource::Hit {
                step: 0,
                midi: 67,
                voice: 1,
            },
            to_step: 1,
            to_midi: 69,
        })
        .unwrap();
        let copied = app
            .editor()
            .workspace()
            .material_context(app.document().project())
            .notes_at(1)
            .unwrap();
        assert_eq!(copied.len(), 2);
        assert!(copied.contains(&other));
        let copy = copied
            .iter()
            .find(|e| e.condition == source.condition)
            .unwrap();
        assert_eq!(copy.velocity, tone.velocity);
        assert_eq!(copy.gate, tone.gate);
        assert_eq!(copy.offset(), source.offset());
        assert_eq!(copy.probability(), source.probability());
        assert_eq!(copy.retrigger(), source.retrigger());
        assert_eq!(
            app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(0)
                .unwrap(),
            vec![source.clone()]
        );
        app.pointer_drag(crate::pointer::DragOp::MovePatternNote {
            from: crate::pointer::PatternNoteSource::Hit {
                step: 0,
                midi: 67,
                voice: 1,
            },
            to_step: 1,
            to_midi: 71,
        })
        .unwrap();
        let moved = app
            .editor()
            .workspace()
            .material_context(app.document().project())
            .notes_at(1)
            .unwrap();
        assert_eq!(moved.len(), 2);
        let merged = moved
            .iter()
            .find(|e| e.condition == source.condition)
            .unwrap();
        assert_eq!(merged.chord().len(), 1);
        assert_eq!(merged.chord()[0].velocity, tone.velocity);
        assert_eq!(merged.chord()[0].gate, tone.gate);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(0)
                .unwrap(),
            vec![source]
        );
        assert_eq!(
            app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(1)
                .unwrap(),
            copied
        );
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
            key: Some(Key::new(67, g_major.clone()).unwrap()),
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
        app.view(crate::Cursor::Lane(lane_id)).unwrap();
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.view(crate::ViewOp::SelectNode { node: node_id })
            .unwrap();
        app.view(crate::ViewOp::SelectPlacement { placement: pl_id })
            .unwrap();
        app.view(crate::Cursor::Score(None, 16)).unwrap();

        // In Definition scope tied to the Chorus placement, editing_key resolves G major (67).
        assert_eq!(
            app.editor()
                .workspace()
                .material_context(app.document().project())
                .key_at(0),
            (67, g_major.as_slice())
        );
        // Typing G4 (MIDI 67) spells as degree 1 of G major (not degree 5 of C major).
        assert_eq!(
            app.editor()
                .workspace()
                .material_context(app.document().project())
                .pitch_for_midi_at(0, 67),
            Pitch::degree(1)
        );
        assert_eq!(Pitch::degree(1).midi(67, &g_major), 67);

        // In Placement exception scope, painting G4 (MIDI 67) writes a degree-1 exception.
        app.view(crate::ViewOp::OpenLocalScope {
            placement: Some(pl_id),
        })
        .unwrap();
        app.view(crate::Cursor::Step(0)).unwrap();
        app.pointer_drag(crate::pointer::DragOp::PaintPatternNote {
            step: 0,
            midi: 67,
            gate: 0.9,
        })
        .unwrap();
        let block = app
            .editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap();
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
        app.view(crate::Cursor::Lane(lane_id)).unwrap();
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.view(crate::ViewOp::SelectNode { node: var_id })
            .unwrap();
        assert_eq!(
            app.editor().workspace().pattern_scope(),
            EditScope::Definition
        );
        app.view(crate::Cursor::Step(0)).unwrap();

        app.open_menu(
            crate::RadialTarget::PatternStep {
                node_id: var_id,
                step: 0,
            },
            crate::RadialOrigin::Keyboard,
        )
        .unwrap();
        app.press_keys(["3", "="]).unwrap();
        app.press_keys([KeyStep::text("75%"), KeyStep::stroke("Enter")])
            .unwrap();
        app.press_key("Esc").unwrap();
        for _ in 0..2 {
            crate::pointer::choose_petal(
                &mut app,
                crate::RadialTarget::PatternStep {
                    node_id: var_id,
                    step: 0,
                },
                |cmd| {
                    matches!(
                        cmd,
                        crate::RadialCommand::PatternNoteTweak {
                            tweak: crate::radial::PatternNoteTweak::RetriggerUp,
                            ..
                        }
                    )
                },
            );
        }

        // Base node remains untouched.
        let base_ev = match &app.document().project().node(base_id).unwrap().body {
            NodeBody::Notes { events, .. } => &events[0],
            _ => panic!("expected Notes"),
        };
        assert!((base_ev.probability() - 1.0).abs() < 1e-6);
        assert_eq!(base_ev.retrigger(), 1);

        // Variation carries the sparse override at step 0.
        let var_ev = match &app.document().project().node(var_id).unwrap().body {
            NodeBody::Variation { changes, .. } => {
                &changes
                    .iter()
                    .find(|c| c.step == 0)
                    .expect("override at step 0")
                    .events[0]
            }
            _ => panic!("expected Variation"),
        };
        assert!((var_ev.probability() - 0.75).abs() < 1e-6);
        assert_eq!(var_ev.retrigger(), 3);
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
        app.view(crate::ViewOp::SelectNode { node: node_id })
            .unwrap();
        assert_eq!(app.editor().workspace().material_position().step(), 0);

        app.studio(StudioCommand::GoDeck(crate::layout::DeckKind::Pattern))
            .unwrap();

        // Split step 0 into 2 sub-steps via Note Radial (`Q -> S -> 2`) to add a hit at +0.50.
        app.press_keys(["q", "s", "2"]).unwrap();
        let step0 = app
            .editor()
            .workspace()
            .material_context(app.document().project())
            .notes_at(app.editor().workspace().material_position().step())
            .unwrap();
        assert_eq!(step0.len(), 2);
        assert!((step0[0].offset() - 0.0).abs() < 1e-4);
        assert!((step0[1].offset() - 0.5).abs() < 1e-4);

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
        app.pointer_material(crate::pointer::MaterialOp::SelectPatternNote { step: 0, voice: 1 })
            .unwrap();
        let foc = focused_offsets(&app);
        assert_eq!(foc.len(), 1);
        assert!((foc[0] - 0.5).abs() < 1e-4);

        app.press_keys(["q", "s", "e"]).unwrap();
        assert!(
            (app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(app.editor().workspace().material_position().step())
                .unwrap()[1]
                .offset()
                - 0.55)
                .abs()
                < 1e-2
        );

        app.pointer_material(crate::pointer::MaterialOp::SelectPatternNote { step: 0, voice: 0 })
            .unwrap();
        let foc2 = focused_offsets(&app);
        assert_eq!(foc2.len(), 1);
        assert!((foc2[0] - 0.0).abs() < 1e-4);

        // Undo back to single downbeat note, then split into triplets (`Q -> S -> 3`), then Undo back to 1.
        app.press_keys(["Ctrl+z", "Ctrl+z"]).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(app.editor().workspace().material_position().step())
                .unwrap()
                .len(),
            1
        );
        app.press_keys(["q", "s", "3"]).unwrap();
        let ev3 = app
            .editor()
            .workspace()
            .material_context(app.document().project())
            .notes_at(app.editor().workspace().material_position().step())
            .unwrap();
        assert_eq!(ev3.len(), 3);
        assert!((ev3[1].offset() - (1.0 / 3.0)).abs() < 1e-3);
        assert!((ev3[2].offset() - (2.0 / 3.0)).abs() < 1e-3);
        app.press_keys(["Ctrl+z"]).unwrap();
        let ev1 = app
            .editor()
            .workspace()
            .material_context(app.document().project())
            .notes_at(app.editor().workspace().material_position().step())
            .unwrap();
        assert_eq!(ev1.len(), 1);
        assert!((ev1[0].offset() - 0.0).abs() < 1e-4);

        // An exact fractional offset is a single undoable edit.
        app.studio(crate::StudioCommand::SetNoteSubStepOffset)
            .unwrap();
        app.press_keys([KeyStep::text("2/3"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!(
            (app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(app.editor().workspace().material_position().step())
                .unwrap()[0]
                .offset()
                - (2.0 / 3.0))
                .abs()
                < 1e-3
        );
        app.press_keys(["Ctrl+z"]).unwrap();
        assert!(
            (app.editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(app.editor().workspace().material_position().step())
                .unwrap()[0]
                .offset()
                - 0.0)
                .abs()
                < 1e-4
        );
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
        app.view(crate::ViewOp::SelectNode { node: node_7_8 })
            .unwrap();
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
        assert_eq!(app.editor().workspace().material_position().step(), 0);
        app.pointer_material(crate::pointer::MaterialOp::SelectPatternStep { step: 14 })
            .unwrap();
        assert_eq!(app.editor().workspace().material_position().step(), 14);
    }
}

// ─── Material Stage, Side-Input & Uses Pickers ───────────────────────────────
mod material_pickers {
    use super::*;
    use crate::controller::editor::picker::{Pick, Picker};
    use crate::layout::TileId;

    impl Picker {
        pub(in crate::controller::editor) fn material_add_stage_picker(
            project: &Project,
            workspace: &workspace::Workspace,
            overlays: &mut OverlayStack,
            tile: TileId,
            anchor_node: Id,
        ) -> Result<String> {
            use cadence_core::material::{ArpMode, NodeBody, NodeType, TransformOp, ValueUnit};

            workspace
                .layout()
                .deck(tile)
                .context("Material Rack closed")?
                .state
                .material
                .edit_scope
                .ensure_stage_editable()?;
            let anchor = project.node(anchor_node).context("Material node missing")?;
            let anchor_name = anchor.display_name();
            let anchor_type = project.node_type(anchor_node)?;

            let first_of_type = |want: NodeType| -> Option<Id> {
                project
                    .nodes
                    .iter()
                    .find(|n| {
                        !project.contains_material(n.id, anchor_node, None)
                            && project.node_type(n.id).ok() == Some(want)
                    })
                    .map(|n| n.id)
            };

            let mut rows = Vec::new();
            if anchor_type == NodeType::Notes {
                rows.push((
                    "Variation",
                    "Step-level delta overrides over base notes",
                    NodeBody::Variation {
                        base: anchor_node,
                        changes: Vec::new(),
                    },
                ));
            }
            let mut stage = |label: &'static str, detail: &'static str, op, side: Option<Id>| {
                rows.push((
                    label,
                    detail,
                    NodeBody::Apply {
                        op,
                        main: anchor_node,
                        bypassed: false,
                        side: side.into_iter().collect(),
                    },
                ));
            };
            const CHANCE: TransformOp = TransformOp::Chance {
                probability: 0.75,
                seed: 1,
            };
            match anchor_type {
                NodeType::Notes => {
                    if let Some(id) = first_of_type(NodeType::Values(ValueUnit::Degrees)) {
                        stage(
                            "Follow",
                            "Move notes along a harmonic Degrees contour",
                            TransformOp::Follow,
                            Some(id),
                        );
                    }
                    stage(
                        "Arp Up ×2",
                        "Arpeggiate chords at double rate",
                        TransformOp::Arp {
                            mode: ArpMode::Up,
                            rate: 2,
                        },
                        None,
                    );
                    stage(
                        "Transpose +12st",
                        "Shift pitch up one octave",
                        TransformOp::Transpose { semitones: 12 },
                        None,
                    );
                    stage(
                        "Transpose -12st",
                        "Shift pitch down one octave",
                        TransformOp::Transpose { semitones: -12 },
                        None,
                    );
                    if let Some(id) = first_of_type(NodeType::Rhythm) {
                        stage(
                            "Mask",
                            "Gate notes using a Rhythm side input",
                            TransformOp::Mask,
                            Some(id),
                        );
                    }
                    if let Some(id) = first_of_type(NodeType::Values(ValueUnit::Normalized)) {
                        stage(
                            "Shape",
                            "Sculpt note velocity & gate from Values",
                            TransformOp::Shape,
                            Some(id),
                        );
                    }
                    stage(
                        "Range Fold",
                        "Fold pitches into C3..C5",
                        TransformOp::RangeFold {
                            low_midi: 48,
                            high_midi: 72,
                        },
                        None,
                    );
                    stage(
                        "Swing 18%",
                        "Delay off-beat 16ths for pocket groove",
                        TransformOp::Swing { amount: 0.18 },
                        None,
                    );
                    stage(
                        "Chance 75%",
                        "Deterministic probability gate per step",
                        CHANCE,
                        None,
                    );
                    stage(
                        "Ratchet ×2",
                        "Subdivide active hits into rapid retriggers",
                        TransformOp::Ratchet { count: 2 },
                        None,
                    );
                    stage(
                        "Velocity 85%",
                        "Scale dynamic intensity across all events",
                        TransformOp::Velocity { scale: 0.85 },
                        None,
                    );
                }
                NodeType::Values(ValueUnit::Degrees) => {
                    if let Some(id) = first_of_type(NodeType::Rhythm) {
                        stage(
                            "Notes From Values",
                            "Sample Degrees contour on a Rhythm pulse into Notes",
                            TransformOp::NotesFromValues {
                                degree_offset: 0,
                                velocity: Velocity::new(0.85)?,
                                gate: NoteGate::new(0.8)?,
                            },
                            Some(id),
                        );
                    }
                }
                NodeType::Rhythm | NodeType::Values(ValueUnit::Normalized) => {}
            }

            stage(
                "Shift +1",
                "Rotate forward by 1 step",
                TransformOp::Shift { steps: 1 },
                None,
            );
            if anchor_type == NodeType::Rhythm {
                stage(
                    "Chance 75%",
                    "Deterministic probability gate per hit",
                    CHANCE,
                    None,
                );
            }
            stage(
                "Reverse",
                "Mirror backward across the period",
                TransformOp::Reverse,
                None,
            );
            stage(
                "Time Scale ×2",
                "Double-time playback speed",
                TransformOp::TimeScale { num: 2, den: 1 },
                None,
            );
            stage(
                "Time Scale ÷2",
                "Half-time playback speed",
                TransformOp::TimeScale { num: 1, den: 2 },
                None,
            );
            if anchor_type == NodeType::Notes {
                if let Some(id) = first_of_type(NodeType::Notes) {
                    stage(
                        "Every 2",
                        "Alternate every 2nd cycle with another Notes node",
                        TransformOp::Every { interval: 2 },
                        Some(id),
                    );
                    stage(
                        "Stack",
                        "Layer another Notes stream polyphonically",
                        TransformOp::Stack,
                        Some(id),
                    );
                    stage(
                        "Concat",
                        "Play sequentially followed by another Notes node",
                        TransformOp::Concat,
                        Some(id),
                    );
                }
            }
            let choices = rows.into_iter().map(|(suffix, detail, body)| {
                (
                    (format!("{anchor_name} · {suffix}"), body),
                    suffix.into(),
                    detail.into(),
                )
            });
            Ok(Picker::choices(
                format!("ADD STAGE AFTER {anchor_name}"),
                "No stage added",
                choices,
                None,
                |(name, body)| Pick::Stage {
                    tile,
                    name,
                    body: Box::new(body),
                },
            )
            .present(overlays))
        }

        pub(in crate::controller::editor) fn material_side_input_picker(
            project: &Project,
            workspace: &workspace::Workspace,
            overlays: &mut OverlayStack,
            tile: TileId,
            target_node: Id,
            side_index: usize,
        ) -> Result<String> {
            workspace
                .layout()
                .deck(tile)
                .context("Material Rack closed")?
                .state
                .material
                .edit_scope
                .ensure_stage_editable()?;
            let target = project.node(target_node).context("Stage node missing")?;
            let roles = target.body.source_roles();
            let (current_side_id, role_label) = roles
                .get(side_index + 1)
                .copied()
                .context("Side input slot missing")?;
            let want_type = project.node_type(current_side_id)?;

            let items: Vec<(Id, String, String)> = project
                .nodes
                .iter()
                .filter(|n| {
                    !project.contains_material(n.id, target_node, None)
                        && project.node_type(n.id).ok() == Some(want_type)
                })
                .map(|n| {
                    (
                        n.id,
                        n.display_name(),
                        format!(
                            "{} · {} stp",
                            n.body.summary(),
                            project.editor_period(n.id).unwrap_or_default()
                        ),
                    )
                })
                .collect();
            ensure!(!items.is_empty(), "No compatible nodes available");
            Ok(Picker::choices(
                format!("SWAP {role_label} ON {}", target.display_name()),
                "Side input unchanged",
                items,
                Some(&current_side_id),
                |with| Pick::Side {
                    tile,
                    node: target_node,
                    slot: side_index,
                    expected: current_side_id,
                    with,
                },
            )
            .present(overlays))
        }

        pub(in crate::controller::editor) fn material_uses_picker(
            project: &Project,
            overlays: &mut OverlayStack,
            node_id: Id,
        ) -> Result<String> {
            let node_name = project
                .node(node_id)
                .map_or_else(|| "Material".into(), Node::display_name);
            let mut rows = Vec::new();
            let bar_map = project.bar_map();

            for at in workspace::Workspace::material_uses(project, node_id) {
                let Some(block) = project.block(at.placement, at.visit) else {
                    continue;
                };
                let Some(pl) = block.as_play() else { continue };
                let lane_name = project.lane(at.lane).map_or("Lane", |l| l.name.as_str());
                let name = project
                    .node(pl.node)
                    .map_or_else(|| "Material".into(), Node::display_name);
                let (bar, beat, _) = bar_map.step_to_bar_beat_step(u64::from(at.song_step));
                let section = block
                    .home
                    .instance()
                    .and_then(|v| project.section(v.section))
                    .map(|sec| format!("{} · ", sec.name))
                    .unwrap_or_default();
                rows.push((
                    (at.lane, at.placement, at.song_step),
                    format!("{lane_name} · {name}"),
                    format!("{section}Bar {bar}.{beat} · {} stp", pl.length_steps),
                ));
            }
            if rows.is_empty() {
                return Ok(format!("'{node_name}' is not placed on Score yet"));
            }
            Ok(Picker::choices(
                format!("USES OF {node_name}"),
                "Stayed on current placement",
                rows,
                None,
                |(lane, placement, step)| Pick::Use {
                    lane,
                    placement,
                    step,
                },
            )
            .present(overlays))
        }
    }
}
