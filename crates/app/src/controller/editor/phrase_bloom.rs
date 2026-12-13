//! Phrase Bloom durations, pitch choices and lens-local interaction.
mod ghosts;
use crate::controller::dispatch::SelectionEdit;

/// Phrase Bloom can only display status or produce a material phrase edit.
pub(in crate::controller) enum BloomOutcome {
    Message(String),
    Select(SelectionEdit),
}
use crate::view::{ComposeContinuationView, ComposePetalView};
use crate::{commands::BloomAction, workspace::MaterialContext, Id};

use cadence_core::domain::NoteGate;

use cadence_core::music::{
    analyze_chord, format_tick_duration, key_prefers_flats, note_name_in_key, step_midi_in_scale,
    NeoRiemannianOp, NoteEvent, MAX_CHORD_TONES, MAX_GATE_STEPS, MIN_GATE_STEPS, TICKS_PER_BEAT,
    TICKS_PER_STEP,
};

/// Minimum span duration in `960 PPQ` ticks (`0.05` step = `12` ticks).
pub const MIN_PHRASE_DUR_TICKS: u32 = 12;
/// 16th-note duration (`240` ticks = `1.0` step).
pub const COMPOSE_DUR_SIXTEENTH_TICKS: u32 = TICKS_PER_STEP;
/// 8th-note duration (`480` ticks = `2.0` steps).
pub const COMPOSE_DUR_EIGHTH_TICKS: u32 = TICKS_PER_STEP * 2;
/// 8th-note triplet duration (`320` ticks = `4/3` steps: 3 equal notes per quarter beat).
pub const COMPOSE_DUR_TRIPLET_TICKS: u32 = TICKS_PER_BEAT / 3;
/// Quarter-note duration (`960` ticks = `4.0` steps).
pub const COMPOSE_DUR_QUARTER_TICKS: u32 = TICKS_PER_BEAT;
/// Half-note duration (`1920` ticks = `8.0` steps).
pub const COMPOSE_DUR_HALF_TICKS: u32 = TICKS_PER_BEAT * 2;

/// Polar continuation petal specification (`key`, `angle_deg`, `label`, `degree_delta`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComposePetalSpec {
    pub key: char,
    pub angle_deg: f32,
    pub label: &'static str,
    pub degree_delta: Option<i16>,
}

/// Authoritative 10-petal left-hand `Phrase Bloom` continuation ring
/// (`W E R T` ↑, `S D F G` ↓, `A` Repeat, `X` Rest).
pub const COMPOSE_PETAL_SPECS: [ComposePetalSpec; 10] = [
    ComposePetalSpec {
        key: 'w',
        angle_deg: -120.0,
        label: "Step ↑",
        degree_delta: Some(1),
    },
    ComposePetalSpec {
        key: 'e',
        angle_deg: -84.0,
        label: "Skip ↑",
        degree_delta: Some(2),
    },
    ComposePetalSpec {
        key: 'r',
        angle_deg: -48.0,
        label: "5th ↑",
        degree_delta: Some(4),
    },
    ComposePetalSpec {
        key: 't',
        angle_deg: -14.0,
        label: "Oct ↑",
        degree_delta: Some(7),
    },
    ComposePetalSpec {
        key: 'a',
        angle_deg: -162.0,
        label: "Repeat",
        degree_delta: Some(0),
    },
    ComposePetalSpec {
        key: 'g',
        angle_deg: 14.0,
        label: "Oct ↓",
        degree_delta: Some(-7),
    },
    ComposePetalSpec {
        key: 'f',
        angle_deg: 48.0,
        label: "5th ↓",
        degree_delta: Some(-4),
    },
    ComposePetalSpec {
        key: 'd',
        angle_deg: 84.0,
        label: "Skip ↓",
        degree_delta: Some(-2),
    },
    ComposePetalSpec {
        key: 's',
        angle_deg: 120.0,
        label: "Step ↓",
        degree_delta: Some(-1),
    },
    ComposePetalSpec {
        key: 'x',
        angle_deg: 162.0,
        label: "Rest",
        degree_delta: None,
    },
];

/// Chord voicing preset / operation shared between `c` in `Phrase Bloom` and the `;` Note Radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PhraseVoicingOp {
    Single,
    Triad,
    Seventh,
    Ninth,
    InvertUp,
}

impl PhraseVoicingOp {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Single => "Single Note",
            Self::Triad => "Triad (1-3-5)",
            Self::Seventh => "7th Chord",
            Self::Ninth => "9th Chord",
            Self::InvertUp => "Invert Voicing ↑",
        }
    }
}

#[inline]
pub fn event_start_tick(ev: &NoteEvent) -> u32 {
    let sub = ((ev.offset.clamp(0.0, 0.9999) * TICKS_PER_STEP as f32).round() as u32)
        .min(TICKS_PER_STEP - 1);
    ev.step.saturating_mul(TICKS_PER_STEP).saturating_add(sub)
}

#[inline]
pub fn event_dur_ticks(ev: &NoteEvent) -> u32 {
    ((ev.gate.as_f32() * TICKS_PER_STEP as f32).round() as u32).max(MIN_PHRASE_DUR_TICKS)
}

#[inline]
pub fn tick_to_step_offset(tick: u32, period_steps: usize) -> (u32, f32) {
    let total_ticks = (period_steps.max(1) as u32).saturating_mul(TICKS_PER_STEP);
    let wrapped = tick % total_ticks.max(TICKS_PER_STEP);
    let step = wrapped / TICKS_PER_STEP;
    let rem = wrapped % TICKS_PER_STEP;
    let offset =
        (((rem as f32 / TICKS_PER_STEP as f32) * 10_000.0).round() / 10_000.0).clamp(0.0, 0.9999);
    (step, offset)
}

#[inline]
pub fn ticks_to_gate(ticks: u32) -> f32 {
    (((ticks.max(MIN_PHRASE_DUR_TICKS) as f32 / TICKS_PER_STEP as f32) * 10_000.0).round()
        / 10_000.0)
        .clamp(MIN_GATE_STEPS, MAX_GATE_STEPS)
}

/// Expand all sounding MIDI pitches (`0..=127`, sorted & deduplicated) of a [`NoteEvent`].
pub fn expand_note_event_midi_pitches(ev: &NoteEvent, root_midi: u8, scale: &[i8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + ev.chord.len());
    out.push(ev.pitch.midi(root_midi, scale));
    for tone in &ev.chord {
        out.push(tone.pitch.midi(root_midi, scale));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Format a chord or single pitch preview string (`"E4"`, `"Am7"`, `"Dm9"`, `"C/E"`).
pub fn format_pitches_preview(pitches: &[u8]) -> String {
    format_pitches_preview_in_key(pitches, false)
}

/// Format a chord or single pitch preview string enharmonically for the active key
/// (e.g., `"D♭4"` / `"D♭maj7"` in `F Minor` vs `"C♯4"` / `"C♯m"` in `E Major`).
pub fn format_pitches_preview_in_key(pitches: &[u8], prefers_flats: bool) -> String {
    if pitches.is_empty() {
        return "Rest".into();
    }
    if pitches.len() == 1 {
        return note_name_in_key(pitches[0], prefers_flats);
    }
    analyze_chord(pitches)
        .map(|c| c.name_in_key(prefers_flats))
        .unwrap_or_else(|| note_name_in_key(pitches[0], prefers_flats))
}

/// Step a slice of MIDI pitches diatonically in `(root_midi, scale)` (or across kit pads / semitones
/// when `kit_keys` is provided), preserving voicing spread within `0..=127`.
pub fn step_voicing_pitches(
    pitches: &[u8],
    degree_delta: i16,
    root_midi: u8,
    scale: &[i8],
    kit_keys: Option<&[u8]>,
) -> Vec<u8> {
    if pitches.is_empty() {
        return Vec::new();
    }
    let max_tones = 1 + MAX_CHORD_TONES;
    let mut out: Vec<u8> = pitches
        .iter()
        .map(|&m| {
            if let Some(keys) = kit_keys.filter(|k| !k.is_empty()) {
                let pos = keys
                    .iter()
                    .position(|&k| k >= m)
                    .unwrap_or(keys.len().saturating_sub(1)) as isize;
                let next = (pos + isize::from(degree_delta)).clamp(0, keys.len() as isize - 1);
                keys[next as usize]
            } else {
                step_midi_in_scale(m, degree_delta, root_midi, scale)
            }
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out.truncate(max_tones);
    out
}

/// Locate the focused event index inside `events` (sorted by `event_start_tick`) at `cursor_tick`:
/// 1. Exact `start_tick == cursor_tick`
/// 2. Active event covering `cursor_tick` (`start_tick <= cursor_tick < start_tick + dur_tick`)
/// 3. Event sharing the same 16th-note `step`
pub fn find_focused_event_index(events: &[NoteEvent], cursor_tick: u32) -> Option<usize> {
    if let Some(idx) = events
        .iter()
        .position(|ev| event_start_tick(ev) == cursor_tick)
    {
        return Some(idx);
    }
    if let Some(idx) = events.iter().position(|ev| {
        let st = event_start_tick(ev);
        st <= cursor_tick && cursor_tick < st.saturating_add(event_dur_ticks(ev))
    }) {
        return Some(idx);
    }
    let step = cursor_tick / TICKS_PER_STEP;
    events.iter().position(|ev| ev.step == step)
}

/// Carve out `[win_start, win_end)` cleanly across existing `NoteEvent`s (trimming events that
/// start before `win_start` and removing events whose onset falls inside `[win_start, win_end)`).
pub fn carve_event_window(events: &[NoteEvent], win_start: u32, win_end: u32) -> Vec<NoteEvent> {
    let mut out = Vec::with_capacity(events.len() + 1);
    for ev in events {
        let st = event_start_tick(ev);
        let end = st.saturating_add(event_dur_ticks(ev));
        if st >= win_start && st < win_end {
            continue;
        }
        if st < win_start && end > win_start {
            let trimmed_dur = win_start.saturating_sub(st);
            if trimmed_dur >= MIN_PHRASE_DUR_TICKS {
                let mut trimmed = ev.clone();
                trimmed.gate = NoteGate::clamped(ticks_to_gate(trimmed_dur));
                for tone in &mut trimmed.chord {
                    if tone.gate > trimmed.gate {
                        tone.gate = trimmed.gate;
                    }
                }
                out.push(trimmed);
            }
            continue;
        }
        out.push(ev.clone());
    }
    out
}

pub(in crate::controller) fn resolve_voicing_root_midi(pitches: &[u8], fallback_midi: u8) -> u8 {
    let Some(&lowest) = pitches.first() else {
        return fallback_midi;
    };
    if pitches.len() >= 2 {
        if let Some(ca) = analyze_chord(pitches) {
            if let Some(&matching) = pitches.iter().find(|&&m| m % 12 == ca.root_pc) {
                return if matching > lowest + 6 && matching >= 12 {
                    matching - 12
                } else {
                    matching
                };
            }
        }
    }
    lowest
}

pub(in crate::controller) fn build_voiced_pitches(
    cur_pitches: &[u8],
    root_midi: u8,
    key_root_midi: u8,
    scale: &[i8],
    op: PhraseVoicingOp,
) -> Vec<u8> {
    let offsets: &[i16] = match op {
        PhraseVoicingOp::Single => &[0],
        PhraseVoicingOp::Triad => &[0, 2, 4],
        PhraseVoicingOp::Seventh => &[0, 2, 4, 6],
        PhraseVoicingOp::Ninth => &[0, 2, 4, 6, 8],
        PhraseVoicingOp::InvertUp => {
            if cur_pitches.len() < 2 {
                &[0, 2, 4]
            } else {
                let mut inv = cur_pitches.to_vec();
                inv[0] = inv[0].saturating_add(12).min(127);
                inv.sort_unstable();
                inv.dedup();
                inv.truncate(1 + MAX_CHORD_TONES);
                return inv;
            }
        }
    };
    let mut out: Vec<u8> = offsets
        .iter()
        .map(|&off| step_midi_in_scale(root_midi, off, key_root_midi, scale))
        .collect();
    out.sort_unstable();
    out.dedup();
    out.truncate(1 + MAX_CHORD_TONES);
    out
}

pub(crate) enum PhraseEdit {
    Continue(usize),
    Split(u8),
    Tie,
    Voicing(Option<PhraseVoicingOp>),
    Triad(NeoRiemannianOp),
}

impl MaterialContext<'_> {
    /// Sorted list of MIDI zone keys when the active Voice Rack is a drum/pad kit.
    pub(crate) fn active_kit_zone_keys(&self) -> Option<Vec<u8>> {
        let voice = self.kit()?;
        let mut keys: Vec<u8> = voice.zones.iter().map(|z| z.low_midi).collect();
        keys.sort_unstable();
        keys.dedup();
        (!keys.is_empty()).then_some(keys)
    }
}

impl crate::workspace::Workspace {
    #[inline]
    pub(crate) fn current_compose_cursor_tick(&self, period: usize) -> u32 {
        let step = (self.pattern_state().position.step() % period.max(1)) as u32;
        let sub = self.bloom().sub_ticks_for(
            self.selection().node(),
            self.pattern_state().position.step(),
        );
        step.saturating_mul(TICKS_PER_STEP).saturating_add(sub)
    }

    pub(in crate::controller::editor) fn toggle_phrase_bloom(
        &mut self,
        project: &crate::Project,
    ) -> String {
        if !self.pattern_canvas_focused()
            || !self.material_context(project).can_edit_current_node_notes()
        {
            self.set_bloom_active(false);
            return "Select an editable Notes pattern to toggle Phrase Bloom".into();
        }
        if self.bloom().active() {
            self.set_bloom_active(false);
            "Phrase Bloom halo closed".into()
        } else {
            self.set_bloom_active(true);
            "Phrase Bloom · Choose a continuation".into()
        }
    }

    pub(in crate::controller::editor) fn bloom_action(
        &mut self,
        action: BloomAction,
    ) -> BloomOutcome {
        let edit = match action {
            BloomAction::Duration(_) | BloomAction::Dotted => {
                if let BloomAction::Duration(ticks) = action {
                    self.set_bloom_duration(ticks);
                } else {
                    self.toggle_bloom_dot();
                }
                let length = format_tick_duration(self.bloom().effective_dur_ticks());
                let dot = if self.bloom().dotted() && !length.ends_with('.') {
                    "."
                } else {
                    ""
                };
                return BloomOutcome::Message(format!("Compose duration → {length}{dot}"));
            }
            BloomAction::BeginTuplet => {
                let active = self.toggle_tuplet();
                return BloomOutcome::Message(
                    if active {
                        "Choose a tuplet subdivision"
                    } else {
                        "Cancelled tuplet split"
                    }
                    .into(),
                );
            }
            BloomAction::CancelTuplet => {
                self.cancel_tuplet();
                return BloomOutcome::Message("Cancelled tuplet split".into());
            }
            BloomAction::Close => {
                self.set_bloom_active(false);
                return BloomOutcome::Message("Phrase Bloom halo closed".into());
            }
            BloomAction::Petal(index) => PhraseEdit::Continue(index),
            BloomAction::Split(divisor) => {
                self.cancel_tuplet();
                PhraseEdit::Split(divisor)
            }
            BloomAction::Tie => PhraseEdit::Tie,
            BloomAction::Voicing => PhraseEdit::Voicing(None),
            BloomAction::Triad(op) => PhraseEdit::Triad(op),
        };
        BloomOutcome::Select(SelectionEdit::Phrase(edit))
    }

    /// Project the 10-petal `ComposeContinuationView` for Pattern `Notes` when Compose Halo is active.
    pub(crate) fn build_pattern_compose_halo(
        &self,
        node_id: Id,
        context: &MaterialContext<'_>,
        page_start: usize,
        page_steps: usize,
        cursor: usize,
        period: usize,
    ) -> Option<ComposeContinuationView> {
        if !self.bloom().active() || !context.can_edit_current_node_notes() {
            return None;
        }
        let (root_midi, scale) = context.key_at(cursor);
        let kit_keys = context.active_kit_zone_keys();
        let step_events = context.notes_at(cursor).ok()?;
        let sub_ticks = self.bloom().sub_ticks_for(Some(node_id), cursor);
        let target_offset = sub_ticks as f32 / TICKS_PER_STEP as f32;
        let focused_ev = step_events.iter().min_by(|a, b| {
            (a.offset - target_offset)
                .abs()
                .total_cmp(&(b.offset - target_offset).abs())
        });

        let fallback_midi = self.bloom().anchor_pitch(root_midi, kit_keys.as_deref());

        let (anchor_offset, anchor_pitches) = if let Some(ev) = focused_ev {
            let mut p = expand_note_event_midi_pitches(ev, root_midi, scale);
            if p.is_empty() {
                p.push(fallback_midi);
            }
            (ev.offset.clamp(0.0, 0.9999), p)
        } else {
            (target_offset.clamp(0.0, 0.9999), vec![fallback_midi])
        };
        let anchor_midi = anchor_pitches.first().copied().unwrap_or(fallback_midi);
        let anchor_step_rel =
            (cursor >= page_start && cursor < page_start + page_steps).then(|| cursor - page_start);

        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let dur_ticks = self
            .bloom()
            .effective_dur_ticks()
            .clamp(MIN_PHRASE_DUR_TICKS, total_ticks.max(MIN_PHRASE_DUR_TICKS));
        let mut dur_label = format_tick_duration(dur_ticks);
        if self.bloom().dotted() && !dur_label.ends_with('.') {
            dur_label.push('.');
        }

        let prefers_flats = key_prefers_flats(root_midi, scale);
        let petals = COMPOSE_PETAL_SPECS
            .into_iter()
            .map(|spec| {
                let (target_pitches, preview_label) = match spec.degree_delta {
                    Some(delta) => {
                        let stepped = step_voicing_pitches(
                            &anchor_pitches,
                            delta,
                            root_midi,
                            scale,
                            kit_keys.as_deref(),
                        );
                        let preview = format_pitches_preview_in_key(&stepped, prefers_flats);
                        (stepped, preview)
                    }
                    None => (Vec::new(), "Rest".into()),
                };
                ComposePetalView {
                    key: spec.key,
                    angle_deg: spec.angle_deg,
                    label: spec.label,
                    degree_delta: spec.degree_delta,
                    preview_label,
                    target_pitches,
                }
            })
            .collect();

        Some(ComposeContinuationView {
            anchor_step_rel,
            anchor_offset,
            anchor_midi,
            dur_ticks,
            dur_label,
            dotted: self.bloom().dotted(),
            petals,
        })
    }
}
