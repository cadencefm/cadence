//! `Phrase Bloom` Piano Roll & Modeless Left-Hand Compose Halo operations on `NoteEvent` patterns:
//! - 10-petal left-hand continuation ring (`W E R T` Step/Skip/5th/Oct ↑, `S D F G` Step/Skip/5th/Oct ↓,
//!   `A` Repeat, `X` Rest)
//! - Rational `960 PPQ` (`240` ticks/step) duration presets (`1..4` = `1/16..1/2`) & `.` dotted multiplier
//! - `/` rational tuplet span subdivision (`÷2`, `÷3`, `÷4`, `÷5`)
//! - `=` true span-merging tie
//! - `Z` extended diatonic chord voicings (`Single -> Triad -> 7th -> 9th -> Invert ↑ -> Single`)
//! - `P`/`L`/`R` Neo-Riemannian parsimonious Tonnetz involutions
//! - Sibling-lane pitched ghost note projection

use crate::view::{ComposeContinuationView, ComposePetalView, GhostNoteView};
use crate::{App, EditScope, Outcome};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{Edit, Id, NodeBody, NodeValue};
use cadence_core::music::{
    analyze_chord, format_tick_duration, key_prefers_flats, note_name_in_key, step_midi_in_scale,
    transform_midi_chord_plr, ChordTone, NeoRiemannianOp, NoteEvent, StepCondition, DEFAULT_GATE,
    DEFAULT_VELOCITY, MAX_CHORD_TONES, MAX_GATE_STEPS, MIN_GATE_STEPS, TICKS_PER_BEAT,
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

fn resolve_voicing_root_midi(pitches: &[u8], fallback_midi: u8) -> u8 {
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

fn build_voiced_pitches(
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

impl App {
    /// Sorted list of MIDI zone keys when the active Voice Rack is a drum/pad kit.
    pub(crate) fn active_kit_zone_keys(&self) -> Option<Vec<u8>> {
        let voice = self
            .selected_voice_rack_id()
            .and_then(|id| self.voice_patch(id))
            .filter(|v| v.is_kit())?;
        let mut keys: Vec<u8> = voice.zones.iter().map(|z| z.low_midi).collect();
        keys.sort_unstable();
        keys.dedup();
        (!keys.is_empty()).then_some(keys)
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
    ) -> NoteEvent {
        let primary_midi = pitches.first().copied().unwrap_or(60);
        let mut ev = NoteEvent::note(step, self.pitch_for_midi(primary_midi))
            .with_offset(offset)
            .with_velocity(Velocity::clamped(velocity.max(0.05)))
            .with_gate(NoteGate::clamped(gate));
        ev.chord = pitches
            .iter()
            .skip(1)
            .take(MAX_CHORD_TONES)
            .map(|&m| ChordTone {
                pitch: self.pitch_for_midi(m),
                velocity: ev.velocity,
                gate: ev.gate,
            })
            .collect();
        ev
    }

    /// Collect all editable [`NoteEvent`]s across `0..period` for the current `selected_node` and `scope`.
    pub(crate) fn collect_editable_phrase_events(&self) -> Result<(usize, Vec<NoteEvent>)> {
        ensure!(
            self.can_edit_current_node_notes(),
            "Open a note source, variation or local placement"
        );
        let node_id = self.selected_node().context("Select a note pattern")?;
        let period = self.current_length().max(1);
        let mut all = Vec::new();

        match self.workspace.pattern_scope() {
            EditScope::Definition => {
                for s in 0..period {
                    let step_u32 = s as u32;
                    let mut evs = self.authored_notes_at(node_id, step_u32)?;
                    for ev in &mut evs {
                        ev.step = step_u32;
                    }
                    all.extend(evs);
                }
            }
            EditScope::Placement(pid) => {
                for s in 0..period {
                    let step_u32 = s as u32;
                    let mut evs =
                        match self.value_of(Some(node_id), EditScope::Placement(pid), s)? {
                            NodeValue::Notes(evs) => evs,
                            _ => bail!("Select note material"),
                        };
                    for ev in &mut evs {
                        ev.step = step_u32;
                        ev.condition = StepCondition::ALWAYS;
                    }
                    all.extend(evs);
                }
            }
        }

        all.sort_by_key(|ev| (event_start_tick(ev), event_dur_ticks(ev)));
        Ok((period, all))
    }

    /// Commit modified multi-step [`NoteEvent`]s across `0..period` in a single atomic Undo entry.
    fn commit_editable_phrase_events(
        &mut self,
        period: usize,
        before: &[NoteEvent],
        after: Vec<NoteEvent>,
        label: String,
    ) -> Result<Outcome> {
        let node_id = self.selected_node().context("Select a note pattern")?;
        let mut before_by_step: Vec<Vec<NoteEvent>> = vec![Vec::new(); period];
        let mut after_by_step: Vec<Vec<NoteEvent>> = vec![Vec::new(); period];
        for ev in before {
            let s = (ev.step as usize) % period;
            let mut c = ev.clone();
            c.step = s as u32;
            before_by_step[s].push(c);
        }
        for ev in after {
            let s = (ev.step as usize) % period;
            let mut c = ev;
            c.step = s as u32;
            after_by_step[s].push(c);
        }

        let mut edits = Vec::new();
        for s in 0..period {
            if before_by_step[s] == after_by_step[s] {
                continue;
            }
            let step_u32 = s as u32;
            let events = std::mem::take(&mut after_by_step[s]);
            let edit = match self.workspace.pattern_scope() {
                EditScope::Definition => match self.node(node_id).map(|n| &n.body) {
                    Some(NodeBody::Notes { .. }) => Edit::SetNote {
                        node: node_id,
                        step: step_u32,
                        events,
                    },
                    Some(NodeBody::Variation { .. }) => Edit::SetVariationStep {
                        node: node_id,
                        step: step_u32,
                        events: Some(events),
                    },
                    _ => bail!("Pattern is not directly editable"),
                },
                EditScope::Placement(placement) => Edit::SetException {
                    placement,
                    step: step_u32,
                    events: Some(events),
                },
            };
            edits.push(edit);
        }

        if edits.is_empty() {
            self.status = label;
            return Ok(Outcome::default());
        }
        self.commit_material(edits, label)
    }

    #[inline]
    pub(crate) fn current_compose_cursor_tick(&self, period: usize) -> u32 {
        let step = (self.workspace.pattern_state().cursor % period.max(1)) as u32;
        let sub = self
            .workspace
            .view()
            .pattern_compose
            .sub_ticks_for(self.selected_node(), self.workspace.pattern_state().cursor);
        step.saturating_mul(TICKS_PER_STEP).saturating_add(sub)
    }

    /// Toggle sibling-lane Ghost Notes (`G` or toolbar `[G] Ghosts` pill).
    pub fn toggle_pattern_ghosts(&mut self) -> Outcome {
        self.workspace.view_mut().pattern_compose.ghosts_visible =
            !self.workspace.view().pattern_compose.ghosts_visible;
        self.status = if self.workspace.view().pattern_compose.ghosts_visible {
            "Sibling Ghost Notes: ON".into()
        } else {
            "Sibling Ghost Notes: OFF".into()
        };
        Outcome::default()
    }

    /// Toggle the `/` Tuplet Subdivision Prompt inside `Phrase Bloom` Compose Mode.
    pub fn toggle_tuplet_split_prompt(&mut self) -> Outcome {
        self.workspace
            .view_mut()
            .pattern_compose
            .tuplet_split_prompt = !self.workspace.view().pattern_compose.tuplet_split_prompt;
        self.status = if self.workspace.view().pattern_compose.tuplet_split_prompt {
            "Choose a tuplet subdivision".into()
        } else {
            "Cancelled tuplet split".into()
        };
        Outcome::default()
    }

    /// Toggle (or force set) the modeless `Phrase Bloom` Left-Hand Compose Halo on Pattern `Notes`.
    pub(crate) fn toggle_phrase_bloom_halo(&mut self, force: Option<bool>) -> Result<Outcome> {
        let can_compose = self.normal_scope() == crate::commands::NormalScope::PatternNotes
            && self.can_edit_current_node_notes();
        if !can_compose {
            self.workspace.view_mut().pattern_compose.active = false;
            self.workspace
                .view_mut()
                .pattern_compose
                .tuplet_split_prompt = false;
            self.status = "Select an editable Notes pattern to toggle Phrase Bloom".into();
            return Ok(Outcome::default());
        }
        let next = force.unwrap_or(!self.workspace.view().pattern_compose.active);
        self.workspace.view_mut().pattern_compose.active = next;
        self.workspace
            .view_mut()
            .pattern_compose
            .tuplet_split_prompt = false;
        if next {
            self.status = "Phrase Bloom · Choose a continuation".into();
        } else {
            self.status = "Phrase Bloom halo closed".into();
        }
        Ok(Outcome::default())
    }

    /// Dispatch a stationary left-hand keystroke while the `Phrase Bloom` Compose Halo is active.
    /// Returns `None` for non-compose keys (`Tab`, `` ` ``, `?`, `Space`, `Q`, `V`, `0`) so workspace
    /// verbs and pies continue working seamlessly alongside the halo.
    pub(crate) fn handle_phrase_bloom_key(
        &mut self,
        key: crate::KeyEvent,
    ) -> Option<Result<Outcome>> {
        use crate::{KeyCode, KeyEventKind, KeyModifiers};
        if !self.is_compose_halo_active()
            || key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        let repeat = key.kind == KeyEventKind::Repeat;
        if self.workspace.view().pattern_compose.tuplet_split_prompt {
            return match key.code {
                KeyCode::Char(c @ '2'..='5') => Some(if repeat {
                    Ok(Outcome::default())
                } else {
                    self.suspend_follow();
                    self.apply_phrase_tuplet_split(c as u8 - b'0')
                }),
                KeyCode::Char('/' | 'c' | 'C') => {
                    if !repeat {
                        self.workspace
                            .view_mut()
                            .pattern_compose
                            .tuplet_split_prompt = false;
                        self.status = "Cancelled tuplet split".into();
                    }
                    Some(Ok(Outcome::default()))
                }
                _ => None,
            };
        }

        let KeyCode::Char(c) = key.code else {
            return None;
        };
        match c {
            'w' | 'e' | 'r' | 't' | 's' | 'd' | 'f' | 'g' | 'a' | 'x' => {
                self.suspend_follow();
                Some(self.apply_compose_petal_char(c))
            }
            '1'..='4' | '.' => {
                if !repeat {
                    self.set_compose_duration_key(c);
                }
                Some(Ok(Outcome::default()))
            }
            '/' => {
                if !repeat {
                    let _ = self.toggle_tuplet_split_prompt();
                }
                Some(Ok(Outcome::default()))
            }
            '=' => Some(if repeat {
                Ok(Outcome::default())
            } else {
                self.suspend_follow();
                self.apply_phrase_tie_merge()
            }),
            'z' | 'Z' => Some(if repeat {
                Ok(Outcome::default())
            } else {
                self.suspend_follow();
                self.cycle_phrase_chord_voicing()
            }),
            'P' => Some(if repeat {
                Ok(Outcome::default())
            } else {
                self.suspend_follow();
                self.apply_phrase_plr(NeoRiemannianOp::Parallel)
            }),
            'L' => Some(if repeat {
                Ok(Outcome::default())
            } else {
                self.suspend_follow();
                self.apply_phrase_plr(NeoRiemannianOp::Leittonwechsel)
            }),
            'R' => Some(if repeat {
                Ok(Outcome::default())
            } else {
                self.suspend_follow();
                self.apply_phrase_plr(NeoRiemannianOp::Relative)
            }),
            'c' | 'C' => Some(if repeat {
                Ok(Outcome::default())
            } else {
                self.toggle_phrase_bloom_halo(Some(false))
            }),
            _ => None,
        }
    }

    /// Handle `1..4` (`1/16`, `1/8`, `1/4`, `1/2`) duration preset or `.` dotted multiplier
    /// inside `Phrase Bloom` Compose Mode.
    pub fn set_compose_duration_key(&mut self, ch: char) -> bool {
        match ch {
            '1' => {
                self.workspace.view_mut().pattern_compose.base_dur_ticks =
                    COMPOSE_DUR_SIXTEENTH_TICKS
            }
            '2' => {
                self.workspace.view_mut().pattern_compose.base_dur_ticks = COMPOSE_DUR_EIGHTH_TICKS
            }
            '3' => {
                self.workspace.view_mut().pattern_compose.base_dur_ticks = COMPOSE_DUR_QUARTER_TICKS
            }
            '4' => {
                self.workspace.view_mut().pattern_compose.base_dur_ticks = COMPOSE_DUR_HALF_TICKS
            }
            '.' => {
                self.workspace.view_mut().pattern_compose.dotted =
                    !self.workspace.view().pattern_compose.dotted;
            }
            _ => return false,
        }
        let eff = self.workspace.view().pattern_compose.effective_dur_ticks();
        let lbl = format_tick_duration(eff);
        let dot = if self.workspace.view().pattern_compose.dotted {
            " (dotted)"
        } else {
            ""
        };
        self.status = format!("Compose Duration: {lbl}{dot} ({eff}t)");
        true
    }

    /// Execute one of the polar continuation petals inside `Phrase Bloom` Compose Mode.
    pub fn apply_compose_petal_by_index(&mut self, idx: usize) -> Result<Outcome> {
        let Some(spec) = COMPOSE_PETAL_SPECS.get(idx).copied() else {
            return Ok(Outcome::default());
        };
        self.apply_compose_petal_char(spec.key)
    }

    /// Execute one of the polar continuation petals by character tag.
    pub fn apply_compose_petal_char(&mut self, ch: char) -> Result<Outcome> {
        let Some(spec) = COMPOSE_PETAL_SPECS.into_iter().find(|s| s.key == ch) else {
            return Ok(Outcome::default());
        };
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.current_compose_cursor_tick(period) % total_ticks;
        let anchor_idx = find_focused_event_index(&events, cursor_tick);
        let (root_midi, scale) = self.editing_key();
        let scale_vec = scale.to_vec();
        let kit_keys = self.active_kit_zone_keys();

        let fallback_midi = if let Some(keys) = kit_keys.as_deref() {
            if keys.contains(&self.workspace.view().pattern_compose.cursor_midi) {
                self.workspace.view().pattern_compose.cursor_midi
            } else {
                keys[0]
            }
        } else if self.workspace.view().pattern_compose.cursor_midi == 60 && root_midi != 60 {
            root_midi
        } else {
            self.workspace.view().pattern_compose.cursor_midi
        };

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
            let mut p = expand_note_event_midi_pitches(ev, root_midi, &scale_vec);
            if p.is_empty() {
                p.push(fallback_midi);
            }
            (next_tick, p, ev.velocity.as_f32())
        } else {
            (cursor_tick, vec![fallback_midi], DEFAULT_VELOCITY)
        };

        let dur = self
            .workspace
            .view()
            .pattern_compose
            .effective_dur_ticks()
            .clamp(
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
            let (next_step, _) = tick_to_step_offset(next_tick, period);
            self.workspace.pattern_state_mut().cursor = next_step as usize;
            self.workspace.select_voice(0);
            self.workspace.set_sub_ticks(next_tick % TICKS_PER_STEP);
            return self.commit_editable_phrase_events(
                period,
                &events,
                updated,
                format!("Compose Rest ({dur_lbl})"),
            );
        };

        let prefers_flats = key_prefers_flats(root_midi, &scale_vec);
        let stepped = step_voicing_pitches(
            &anchor_pitches,
            degree_delta,
            root_midi,
            &scale_vec,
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
        );

        let mut updated = carve_event_window(&events, write_start, write_start.saturating_add(dur));
        updated.push(new_ev);
        updated.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));

        self.workspace.pattern_state_mut().cursor = write_step as usize;
        self.workspace.select_voice(0);
        self.workspace.view_mut().pattern_compose.cursor_midi = primary_midi;
        self.workspace.set_sub_ticks(write_start % TICKS_PER_STEP);

        let mut out = self.commit_editable_phrase_events(
            period,
            &events,
            updated,
            format!("Compose {} → {preview} ({dur_lbl})", spec.label),
        )?;
        self.attach_note_audition(&mut out, primary_midi, anchor_vel);
        Ok(out)
    }

    /// Subdivide the focused note/chord span into `divisor` (`2..=5`) equal rational sub-spans,
    /// stepping single-note pitches diatonically in scale (or repeating chord voicings).
    pub fn apply_phrase_tuplet_split(&mut self, divisor: u8) -> Result<Outcome> {
        self.workspace
            .view_mut()
            .pattern_compose
            .tuplet_split_prompt = false;
        if !(2..=5).contains(&divisor) {
            return Ok(Outcome::default());
        }
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.current_compose_cursor_tick(period) % total_ticks;
        let Some(idx) = find_focused_event_index(&events, cursor_tick) else {
            self.status = "No note at cursor to split into tuplet".into();
            return Ok(Outcome::default());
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
            self.status = format!("Span too short ({span_ticks}t) to split into ÷{divisor}");
            return Ok(Outcome::default());
        }

        let (root_midi, scale) = self.editing_key();
        let scale_vec = scale.to_vec();
        let kit_keys = self.active_kit_zone_keys();
        let orig_pitches = expand_note_event_midi_pitches(&target, root_midi, &scale_vec);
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
                step_voicing_pitches(
                    &[base_m],
                    deg_step,
                    root_midi,
                    &scale_vec,
                    kit_keys.as_deref(),
                )
            };

            let (sub_step, sub_offset) = tick_to_step_offset(sub_start, period);
            let mut sub_ev = self.build_note_event_from_midis(
                sub_step,
                sub_offset,
                &sub_pitches,
                target.velocity.as_f32(),
                ticks_to_gate(sub_dur),
            );
            sub_ev.probability = target.probability;
            sub_ev.condition = target.condition;
            updated.push(sub_ev);
        }

        updated.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));
        let (focus_step, _) = tick_to_step_offset(target_start, period);
        self.workspace.pattern_state_mut().cursor = focus_step as usize;
        self.workspace.select_voice(0);
        self.workspace.set_sub_ticks(target_start % TICKS_PER_STEP);

        let mut out = self.commit_editable_phrase_events(
            period,
            &events,
            updated,
            format!("Split span into ÷{divisor} tuplet"),
        )?;
        if let Some(&first_m) = orig_pitches.first() {
            self.attach_note_audition(&mut out, first_m, target.velocity.as_f32());
        }
        Ok(out)
    }

    /// True span-merging tie (`=`): absorbs the next subsequent note event's duration into the
    /// focused note event (`gate = next_end - cur_start`) as a single atomic Undo action.
    pub fn apply_phrase_tie_merge(&mut self) -> Result<Outcome> {
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.current_compose_cursor_tick(period) % total_ticks;
        let Some(idx) = find_focused_event_index(&events, cursor_tick) else {
            self.status = "No note at cursor to tie".into();
            return Ok(Outcome::default());
        };
        if idx + 1 >= events.len() {
            self.status = "At end of phrase — nothing right to tie".into();
            return Ok(Outcome::default());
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
        cur.gate = NoteGate::new(merged_gate)?;
        for tone in &mut cur.chord {
            tone.gate = cur.gate;
        }
        let cur_step = cur.step as usize;

        self.workspace.pattern_state_mut().cursor = cur_step;
        self.workspace.select_voice(0);
        self.workspace.set_sub_ticks(cur_start % TICKS_PER_STEP);
        self.commit_editable_phrase_events(
            period,
            &events,
            updated,
            format!(
                "Tied note at step {} → len {:.2}",
                cur_step + 1,
                merged_gate
            ),
        )
    }

    /// Cycle `c` chord voicing on the focused event (`Single -> Triad -> 7th -> 9th -> Invert ↑ -> Single`),
    /// or create a diatonic triad at cursor when empty.
    pub fn cycle_phrase_chord_voicing(&mut self) -> Result<Outcome> {
        let (period, events) = self.collect_editable_phrase_events()?;
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.current_compose_cursor_tick(period) % total_ticks;
        let (root_midi, scale) = self.editing_key();
        let scale_vec = scale.to_vec();

        let op = if let Some(idx) = find_focused_event_index(&events, cursor_tick) {
            let cur_pitches = expand_note_event_midi_pitches(&events[idx], root_midi, &scale_vec);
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
        };
        self.apply_phrase_voicing_op(op)
    }

    /// Apply an explicit [`PhraseVoicingOp`] to the focused note event (or create one at cursor).
    pub fn apply_phrase_voicing_op(&mut self, op: PhraseVoicingOp) -> Result<Outcome> {
        let (period, mut events) = self.collect_editable_phrase_events()?;
        let before = events.clone();
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.current_compose_cursor_tick(period) % total_ticks;
        let (key_root, scale) = self.editing_key();
        let scale_vec = scale.to_vec();
        let fallback_midi =
            if self.workspace.view().pattern_compose.cursor_midi == 60 && key_root != 60 {
                key_root
            } else {
                self.workspace.view().pattern_compose.cursor_midi
            };

        let (voiced_pitches, vel) = if let Some(idx) =
            find_focused_event_index(&events, cursor_tick)
        {
            let cur_pitches = expand_note_event_midi_pitches(&events[idx], key_root, &scale_vec);
            let root_midi = resolve_voicing_root_midi(&cur_pitches, fallback_midi);
            let next_pitches =
                build_voiced_pitches(&cur_pitches, root_midi, key_root, &scale_vec, op);
            let vel = events[idx].velocity.as_f32();
            let gate = events[idx].gate.as_f32();
            let mut replacement = self.build_note_event_from_midis(
                events[idx].step,
                events[idx].offset,
                &next_pitches,
                vel,
                gate,
            );
            replacement.condition = events[idx].condition;
            replacement.probability = events[idx].probability;
            replacement.retrigger = events[idx].retrigger;
            events[idx] = replacement;
            (next_pitches, vel)
        } else {
            let next_pitches =
                build_voiced_pitches(&[fallback_midi], fallback_midi, key_root, &scale_vec, op);
            let (step, offset) = tick_to_step_offset(cursor_tick, period);
            let gate = ticks_to_gate(self.workspace.view().pattern_compose.effective_dur_ticks());
            let new_ev = self.build_note_event_from_midis(
                step,
                offset,
                &next_pitches,
                DEFAULT_VELOCITY,
                gate,
            );
            events.push(new_ev);
            events.sort_by_key(|e| (event_start_tick(e), event_dur_ticks(e)));
            (next_pitches, DEFAULT_VELOCITY)
        };

        let (v_root, v_scale) = self.editing_key();
        let preview =
            format_pitches_preview_in_key(&voiced_pitches, key_prefers_flats(v_root, v_scale));
        if let Some(&first_m) = voiced_pitches.first() {
            self.workspace.view_mut().pattern_compose.cursor_midi = first_m;
        }
        self.clamp_note_voice();
        let mut out = self.commit_editable_phrase_events(
            period,
            &before,
            events,
            format!("Voicing {} → {preview}", op.label()),
        )?;
        if let Some(&first_m) = voiced_pitches.first() {
            self.attach_note_audition(&mut out, first_m, vel);
        }
        Ok(out)
    }

    /// Apply a Neo-Riemannian `P`/`L`/`R` transformation across 1-note, 3-note, and 4+ note chords.
    pub fn apply_phrase_plr(&mut self, op: NeoRiemannianOp) -> Result<Outcome> {
        let (period, mut events) = self.collect_editable_phrase_events()?;
        let before = events.clone();
        let total_ticks = (period.max(1) as u32).saturating_mul(TICKS_PER_STEP);
        let cursor_tick = self.current_compose_cursor_tick(period) % total_ticks;
        let Some(idx) = find_focused_event_index(&events, cursor_tick) else {
            self.status = format!(
                "No note or chord at cursor for Tonnetz {}",
                op.short_label()
            );
            return Ok(Outcome::default());
        };

        let (key_root, scale) = self.editing_key();
        let scale_vec = scale.to_vec();
        let prefers_flats = key_prefers_flats(key_root, &scale_vec);
        let cur_pitches = expand_note_event_midi_pitches(&events[idx], key_root, &scale_vec);
        let before_lbl = format_pitches_preview_in_key(&cur_pitches, prefers_flats);
        let Some(transformed) = transform_midi_chord_plr(&cur_pitches, op) else {
            self.status = "Unable to apply P/L/R to current pitch set".into();
            return Ok(Outcome::default());
        };
        let after_lbl = format_pitches_preview_in_key(&transformed, prefers_flats);
        let vel = events[idx].velocity.as_f32();
        let gate = events[idx].gate.as_f32();
        let mut replacement = self.build_note_event_from_midis(
            events[idx].step,
            events[idx].offset,
            &transformed,
            vel,
            gate,
        );
        replacement.condition = events[idx].condition;
        replacement.probability = events[idx].probability;
        replacement.retrigger = events[idx].retrigger;
        events[idx] = replacement;

        if let Some(&first_m) = transformed.first() {
            self.workspace.view_mut().pattern_compose.cursor_midi = first_m;
        }
        self.clamp_note_voice();
        let mut out = self.commit_editable_phrase_events(
            period,
            &before,
            events,
            format!("Tonnetz {}: {before_lbl} → {after_lbl}", op.short_label()),
        )?;
        if let Some(&first_m) = transformed.first() {
            self.attach_note_audition(&mut out, first_m, vel);
        }
        Ok(out)
    }

    /// Project the 10-petal `ComposeContinuationView` for Pattern `Notes` when Compose Halo is active.
    pub(crate) fn build_pattern_compose_halo(
        &self,
        node_id: Id,
        scope: EditScope,
        page_start: usize,
        page_steps: usize,
        cursor: usize,
        period: usize,
    ) -> Option<ComposeContinuationView> {
        let compose_on = self.overlays.is_empty()
            && self.input.workspace_mode != crate::state::WorkspaceMode::Jam
            && self.workspace.view().pattern_compose.active;
        if !compose_on {
            return None;
        }
        let editable = match scope {
            EditScope::Definition => self.node(node_id).is_some_and(|n| {
                matches!(n.body, NodeBody::Notes { .. } | NodeBody::Variation { .. })
            }),
            EditScope::Placement(_) => true,
        };
        if !editable {
            return None;
        }

        let (root_midi, scale) = self.editing_key();
        let scale_vec = scale.to_vec();
        let kit_keys = self.active_kit_zone_keys();

        let step_events = match scope {
            EditScope::Definition => self.authored_notes_at(node_id, cursor as u32).ok(),
            EditScope::Placement(pid) => self
                .value_of(Some(node_id), EditScope::Placement(pid), cursor)
                .ok()
                .and_then(|v| match v {
                    NodeValue::Notes(evs) => Some(evs),
                    _ => None,
                }),
        }
        .unwrap_or_default();

        let sub_ticks = self
            .workspace
            .view()
            .pattern_compose
            .sub_ticks_for(Some(node_id), cursor);
        let target_offset = sub_ticks as f32 / TICKS_PER_STEP as f32;
        let focused_ev = step_events.iter().min_by(|a, b| {
            (a.offset - target_offset)
                .abs()
                .total_cmp(&(b.offset - target_offset).abs())
        });

        let fallback_midi = if let Some(keys) = kit_keys.as_deref() {
            if keys.contains(&self.workspace.view().pattern_compose.cursor_midi) {
                self.workspace.view().pattern_compose.cursor_midi
            } else {
                keys[0]
            }
        } else if self.workspace.view().pattern_compose.cursor_midi == 60 && root_midi != 60 {
            root_midi
        } else {
            self.workspace.view().pattern_compose.cursor_midi
        };

        let (anchor_offset, anchor_pitches) = if let Some(ev) = focused_ev {
            let mut p = expand_note_event_midi_pitches(ev, root_midi, &scale_vec);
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
            .workspace
            .view()
            .pattern_compose
            .effective_dur_ticks()
            .clamp(MIN_PHRASE_DUR_TICKS, total_ticks.max(MIN_PHRASE_DUR_TICKS));
        let mut dur_label = format_tick_duration(dur_ticks);
        if self.workspace.view().pattern_compose.dotted && !dur_label.ends_with('.') {
            dur_label.push('.');
        }

        let prefers_flats = key_prefers_flats(root_midi, &scale_vec);
        let petals = COMPOSE_PETAL_SPECS
            .into_iter()
            .map(|spec| {
                let (target_pitches, preview_label) = match spec.degree_delta {
                    Some(delta) => {
                        let stepped = step_voicing_pitches(
                            &anchor_pitches,
                            delta,
                            root_midi,
                            &scale_vec,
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
            dotted: self.workspace.view().pattern_compose.dotted,
            petals,
        })
    }

    /// Project concurrent pitched ghost notes from unmuted non-kit sibling lanes across
    /// `[page_start .. page_start + page_steps)`.
    pub(crate) fn collect_sibling_ghost_notes(
        &self,
        node_id: Id,
        scope: EditScope,
        page_start: usize,
        page_steps: usize,
        min_midi: &mut u8,
        max_midi: &mut u8,
    ) -> Vec<GhostNoteView> {
        if !self.workspace.view().pattern_compose.ghosts_visible || page_steps == 0 {
            return Vec::new();
        }
        let project = self.doc.project();
        if project.lanes.len() < 2 {
            return Vec::new();
        }

        let sheets = project.sheets();
        let active_lane_id = match scope {
            EditScope::Placement(pid) => self.placement(pid).map(|(lane, _)| lane.id),
            EditScope::Definition => self.selected_lane().or_else(|| {
                project.lanes.iter().find_map(|l| {
                    sheets
                        .lane(l.id)
                        .iter()
                        .any(|b| {
                            b.as_play().is_some_and(|pl| {
                                pl.node == node_id || project.derives_from(pl.node, node_id)
                            })
                        })
                        .then_some(l.id)
                })
            }),
        };

        let anchor_song_step: u64 = match scope {
            EditScope::Placement(pid) => self
                .block(pid)
                .and_then(|b| b.as_play().map(|pl| pl.start_step.max(0) as u64))
                .unwrap_or(0),
            EditScope::Definition => self
                .selected_placement()
                .and_then(|pid| self.block(pid))
                .and_then(|b| {
                    b.as_play()
                        .filter(|pl| pl.node == node_id || project.derives_from(pl.node, node_id))
                        .map(|pl| pl.start_step.max(0) as u64)
                })
                .or_else(|| {
                    active_lane_id.and_then(|lid| {
                        sheets.lane(lid).iter().find_map(|b| {
                            b.as_play()
                                .filter(|pl| {
                                    pl.node == node_id || project.derives_from(pl.node, node_id)
                                })
                                .map(|_| u64::from(b.from))
                        })
                    })
                })
                .unwrap_or(0),
        };

        let live_vals = self.session.performance().live_values();
        // The document score already resolves the sheets, conductor, conditions and
        // swing. A live value can change that result, and a solo-suppressed or
        // pending-unmute sibling can be missing from the compiled score entirely.
        let score = self.doc.compiled();
        let siblings: Vec<_> = project
            .lanes
            .iter()
            .filter(|lane| {
                Some(lane.id) != active_lane_id
                    && !self.effective_lane_muted(lane.id)
                    && !project
                        .voice_patch(lane.rack)
                        .is_some_and(cadence_core::rack::RackPatch::is_kit)
            })
            .map(|lane| {
                (
                    lane,
                    live_vals.is_empty() && self.flags().lane_enabled(lane.id),
                )
            })
            .collect();
        if siblings.is_empty() {
            return Vec::new();
        }
        let mut ghosts = Vec::new();
        let mut sounding = Vec::new();
        let start = anchor_song_step.saturating_add(page_start as u64);
        let end = start
            .saturating_add(page_steps as u64)
            .min(score.arrangement_steps() as u64);
        for (rel, song_step) in (start..end).enumerate() {
            let events = score.step_events(song_step);
            for &(lane, compiled) in &siblings {
                let Some(played) = sheets.at(lane.id, song_step) else {
                    continue;
                };
                let Some(pl) = played.as_play() else {
                    continue;
                };
                if pl.node == node_id {
                    continue;
                }
                let mut push = |offset: f32, midi: u8, gate: f32| {
                    *min_midi = (*min_midi).min(midi);
                    *max_midi = (*max_midi).max(midi);
                    ghosts.push(GhostNoteView {
                        step_rel: rel,
                        offset: offset.clamp(0.0, 0.9999),
                        midi,
                        gate: gate.clamp(0.15, MAX_GATE_STEPS),
                        lane_id: lane.id,
                    });
                };
                if compiled {
                    for event in events.iter().filter(|e| e.lane_id == Some(lane.id)) {
                        push(event.offset, event.midi, event.gate);
                        for tone in event.chord_tones() {
                            push(event.offset, tone.midi, tone.gate);
                        }
                    }
                    continue;
                }
                sounding.clear();
                if project
                    .placement_notes_at(
                        lane,
                        pl,
                        played.instance,
                        played.from,
                        song_step as u32,
                        live_vals,
                        &mut sounding,
                    )
                    .is_err()
                {
                    continue;
                }
                for sn in &sounding {
                    push(sn.offset, sn.midi, sn.gate);
                }
            }
        }
        ghosts
    }
}
