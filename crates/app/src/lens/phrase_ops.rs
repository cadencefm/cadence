//! `PhraseBloom` creative suite: note-head `COMPOSE` polar continuation radial (`uiopymnbr`),
//! scale-degree punch & chord stacking (`1..7`, `Shift+1..7`), `/` rational tuplet span splitting,
//! `=` true span-merging tie, `c` extended chord voicings, `P`/`L`/`R` extended harmony, and
//! diatonic `k`/`j` event transposition.

use super::{
    LensController, LensKeyOutcome, PHRASE_DUR_QUARTER_TICKS, PHRASE_GRID_DUPLET_TICKS,
    PHRASE_GRID_SIXTEENTH_TICKS, PHRASE_GRID_TRIPLET_TICKS,
};
use crate::action::Action;
use crate::view::{ComposeContinuationView, ComposePetalView};
use cadence_core::graph::{
    NodeId, NoteSpan, NotesSpec, PitchSpec, ScaleSpec, TupletGroup, MAX_CHORD_TONES, MAX_DUR_TICKS,
    MIN_DUR_TICKS, TICKS_PER_STEP,
};
use cadence_core::music::{
    analyze_chord, format_tick_duration, note_name, step_midi_in_scale, transform_midi_chord_plr,
    NeoRiemannianOp,
};
use serde::{Deserialize, Serialize};

/// Polar continuation petal specification (`key`, `angle_deg`, `label`, `degree_delta`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComposePetalSpec {
    pub key: char,
    pub angle_deg: f32,
    pub label: &'static str,
    pub degree_delta: Option<i16>,
}

/// Authoritative 9-petal polar `COMPOSE` continuation ring (`uiopymnbr`).
pub const COMPOSE_PETAL_SPECS: [ComposePetalSpec; 9] = [
    ComposePetalSpec {
        key: 'u',
        angle_deg: -118.0,
        label: "Step ↑",
        degree_delta: Some(1),
    },
    ComposePetalSpec {
        key: 'i',
        angle_deg: -76.0,
        label: "Skip ↑",
        degree_delta: Some(2),
    },
    ComposePetalSpec {
        key: 'o',
        angle_deg: -36.0,
        label: "5th ↑",
        degree_delta: Some(4),
    },
    ComposePetalSpec {
        key: 'p',
        angle_deg: 6.0,
        label: "Oct ↑",
        degree_delta: Some(7),
    },
    ComposePetalSpec {
        key: 'y',
        angle_deg: -162.0,
        label: "Repeat",
        degree_delta: Some(0),
    },
    ComposePetalSpec {
        key: 'b',
        angle_deg: 46.0,
        label: "5th ↓",
        degree_delta: Some(-4),
    },
    ComposePetalSpec {
        key: 'n',
        angle_deg: 86.0,
        label: "Skip ↓",
        degree_delta: Some(-2),
    },
    ComposePetalSpec {
        key: 'm',
        angle_deg: 126.0,
        label: "Step ↓",
        degree_delta: Some(-1),
    },
    ComposePetalSpec {
        key: 'r',
        angle_deg: 180.0,
        label: "Rest",
        degree_delta: None,
    },
];

/// Chord voicing preset / operation shared between `c` in `PhraseBloom` and `[c] Voicing ▸` radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhraseVoicingOp {
    Single,
    Triad,
    Seventh,
    Ninth,
    InvertUp,
}

/// Expand all pitches of a [`NoteSpan`] (both `PitchSpec::Midi` and `PitchSpec::Degree` chord voicings)
/// into sorted, deduplicated MIDI notes (`0..=127`).
pub fn expand_note_span_midi_pitches(span: &NoteSpan, scale: &ScaleSpec) -> Vec<u8> {
    let mut out = Vec::with_capacity(span.notes.len().max(4));
    for &p in &span.notes {
        match p {
            PitchSpec::Midi(m) => out.push(m.min(127)),
            PitchSpec::Degree {
                degree,
                accidental,
                octave,
                chord,
            } => {
                for &off in chord.degree_offsets() {
                    let deg = step_nonzero_degree(i16::from(degree), i16::from(off));
                    out.push(scale.degree_to_midi(deg, accidental, octave));
                }
            }
            PitchSpec::Trigger => out.push(36),
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[inline]
fn step_nonzero_degree(base: i16, delta: i16) -> i16 {
    let zero_based = if base > 0 { base - 1 } else { base };
    let next = zero_based + delta;
    if next >= 0 {
        next + 1
    } else {
        next
    }
}

/// Locate the focused span index in `ns.events` at `cursor_tick`:
/// 1. Exact `start_tick == cursor_tick`
/// 2. Active span covering `cursor_tick` (`start_tick <= cursor_tick < start_tick + dur_tick`)
/// 3. Span sharing the same 16th-note `step_index`
pub fn find_focused_span_index(ns: &NotesSpec, cursor_tick: u32) -> Option<usize> {
    find_focused_span_in_events(&ns.events, cursor_tick)
}

/// Locate the focused span index inside an event slice at `cursor_tick`.
pub fn find_focused_span_in_events(events: &[NoteSpan], cursor_tick: u32) -> Option<usize> {
    if let Some(idx) = events.iter().position(|ev| ev.start_tick == cursor_tick) {
        return Some(idx);
    }
    if let Some(idx) = events.iter().position(|ev| {
        ev.start_tick <= cursor_tick && cursor_tick < ev.start_tick.saturating_add(ev.dur_tick)
    }) {
        return Some(idx);
    }
    let step = (cursor_tick / TICKS_PER_STEP) as u16;
    events.iter().position(|ev| ev.step_index() == step)
}

/// Format a chord or single pitch preview string (`"E4"`, `"Am7"`, `"Dm9"`, `"C/E"`).
pub fn format_pitches_preview(pitches: &[u8]) -> String {
    if pitches.is_empty() {
        return "Rest".into();
    }
    if pitches.len() == 1 {
        return note_name(pitches[0]);
    }
    analyze_chord(pitches)
        .map(|c| c.name())
        .unwrap_or_else(|| note_name(pitches[0]))
}

/// Step a slice of MIDI pitches diatonically in `scale`, preserving voicing spread within `0..=127`.
pub fn step_voicing_in_scale(pitches: &[u8], degree_delta: i16, scale: &ScaleSpec) -> Vec<u8> {
    if pitches.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<u8> = pitches
        .iter()
        .map(|&m| step_midi_in_scale(m, degree_delta, scale.root_midi, &scale.intervals))
        .collect();
    out.sort_unstable();
    out.dedup();
    out.truncate(MAX_CHORD_TONES);
    out
}

/// Project `PhraseBloomLensView.compose_radial` when `lens.compose_mode` is active.
pub fn build_compose_continuation_view(
    lens: &LensController,
    ns: &NotesSpec,
    scale: &ScaleSpec,
    total_ticks: u32,
) -> ComposeContinuationView {
    let cursor = lens.phrase_cursor_tick % total_ticks.max(1);
    let anchor_span_index = find_focused_span_index(ns, cursor);
    let (anchor_tick, anchor_pitches) = if let Some(idx) = anchor_span_index {
        let ev = &ns.events[idx];
        let mut p = expand_note_span_midi_pitches(ev, scale);
        if p.is_empty() {
            p.push(lens.phrase_cursor_midi);
        }
        (ev.start_tick, p)
    } else {
        (cursor, vec![lens.phrase_cursor_midi])
    };
    let anchor_midi = anchor_pitches
        .first()
        .copied()
        .unwrap_or(lens.phrase_cursor_midi);
    let dur_ticks = lens
        .compose_effective_dur_ticks()
        .clamp(MIN_DUR_TICKS, total_ticks.max(MIN_DUR_TICKS));
    let dur_label = format_tick_duration(dur_ticks);

    let petals = COMPOSE_PETAL_SPECS
        .into_iter()
        .map(|spec| {
            let (target_pitches, preview_label) = match spec.degree_delta {
                Some(delta) => {
                    let stepped = step_voicing_in_scale(&anchor_pitches, delta, scale);
                    let preview = format_pitches_preview(&stepped);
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

    ComposeContinuationView {
        anchor_span_index,
        anchor_tick,
        anchor_midi,
        dur_ticks,
        dur_label,
        dotted: lens.compose_dotted,
        petals,
    }
}

/// Handle `1..4` duration or `.` dotted toggle inside `PhraseBloom` `COMPOSE` mode.
pub fn handle_compose_duration_key(lens: &mut LensController, ch: char) -> Option<LensKeyOutcome> {
    match ch {
        '1' => {
            lens.compose_base_dur_ticks = PHRASE_GRID_SIXTEENTH_TICKS;
        }
        '2' => {
            lens.compose_base_dur_ticks = PHRASE_GRID_DUPLET_TICKS;
        }
        '3' => {
            lens.compose_base_dur_ticks = PHRASE_GRID_TRIPLET_TICKS;
        }
        '4' => {
            lens.compose_base_dur_ticks = PHRASE_DUR_QUARTER_TICKS;
        }
        '.' => {
            lens.compose_dotted = !lens.compose_dotted;
        }
        _ => return None,
    }
    let eff = lens.compose_effective_dur_ticks();
    let lbl = format_tick_duration(eff);
    Some(LensKeyOutcome::StatusToast(format!(
        "Compose Duration: {lbl} ({eff}t)"
    )))
}

/// Execute one of the 9 `uiopymnbr` polar continuation petals inside `PhraseBloom` `COMPOSE` mode.
pub fn apply_compose_petal(
    lens: &mut LensController,
    ns: &NotesSpec,
    node_id: NodeId,
    scale: &ScaleSpec,
    total_ticks: u32,
    ch: char,
) -> Option<LensKeyOutcome> {
    let spec = COMPOSE_PETAL_SPECS.into_iter().find(|s| s.key == ch)?;
    let total = total_ticks.max(TICKS_PER_STEP);
    let cursor = lens.phrase_cursor_tick % total;
    let anchor_idx = find_focused_span_index(ns, cursor);

    let (write_start, anchor_pitches, anchor_vel) = if let Some(idx) = anchor_idx {
        let ev = &ns.events[idx];
        let next_tick = ev.start_tick.saturating_add(ev.dur_tick) % total;
        let mut p = expand_note_span_midi_pitches(ev, scale);
        if p.is_empty() {
            p.push(lens.phrase_cursor_midi);
        }
        (next_tick, p, ev.velocity)
    } else {
        (cursor, vec![lens.phrase_cursor_midi], 0.85)
    };

    let dur = lens.compose_effective_dur_ticks().clamp(
        MIN_DUR_TICKS,
        total.saturating_sub(write_start).max(MIN_DUR_TICKS),
    );
    let dur_lbl = format_tick_duration(dur);

    let Some(degree_delta) = spec.degree_delta else {
        // Rest (`r`): clear/trim covered window `[write_start, write_start + dur)` if occupied,
        // or simply advance `phrase_cursor_tick` across the rest!
        let rest_end = write_start.saturating_add(dur);
        let mut updated = carve_span_window(&ns.events, write_start, rest_end);
        lens.phrase_cursor_tick = rest_end % total;
        if updated != ns.events {
            updated.sort_by_key(|e| (e.start_tick, e.dur_tick));
            return Some(LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
                node: node_id,
                events: updated,
                coalesce_step: None,
            }));
        }
        return Some(LensKeyOutcome::StatusToast(format!(
            "Compose: Rest ({dur_lbl})"
        )));
    };

    let stepped = step_voicing_in_scale(&anchor_pitches, degree_delta, scale);
    let primary_midi = stepped.first().copied().unwrap_or(lens.phrase_cursor_midi);
    let preview = format_pitches_preview(&stepped);
    let mut new_span = NoteSpan::chord(
        write_start,
        dur,
        stepped.into_iter().map(PitchSpec::Midi).collect(),
    )
    .with_velocity(anchor_vel);
    if dur == PHRASE_GRID_TRIPLET_TICKS {
        let idx = ((write_start / PHRASE_GRID_TRIPLET_TICKS) % 3) as u8;
        new_span.tuplet_group = Some(TupletGroup::triplet(idx));
    }

    let mut events = carve_span_window(&ns.events, write_start, write_start.saturating_add(dur));
    events.push(new_span);
    events.sort_by_key(|e| (e.start_tick, e.dur_tick));

    // Focus the newly written span so the next `uiopymnbr` key chains seamlessly from its tail!
    lens.phrase_cursor_tick = write_start;
    lens.phrase_cursor_midi = primary_midi;

    let _ = preview;
    Some(LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: None,
    }))
}

/// Carve out `[win_start, win_end)` cleanly across existing spans (truncating spans that start
/// before `win_start` and removing spans whose onset falls inside `[win_start, win_end)`).
pub fn carve_span_window(events: &[NoteSpan], win_start: u32, win_end: u32) -> Vec<NoteSpan> {
    let mut out = Vec::with_capacity(events.len() + 1);
    for ev in events {
        let ev_end = ev.start_tick.saturating_add(ev.dur_tick);
        if ev.start_tick >= win_start && ev.start_tick < win_end {
            continue;
        }
        if ev.start_tick < win_start && ev_end > win_start {
            let trimmed_dur = win_start.saturating_sub(ev.start_tick);
            if trimmed_dur >= MIN_DUR_TICKS {
                let mut trimmed = ev.clone();
                trimmed.dur_tick = trimmed_dur;
                trimmed.tie_next = false;
                out.push(trimmed);
            }
            continue;
        }
        out.push(ev.clone());
    }
    out
}

/// Map `Shift+1..7` symbols (`!@#$%^&`) or shifted `'1'..'7'` to scale degrees `1..=7`.
#[inline]
pub const fn shifted_degree_from_char(ch: char, shift: bool) -> Option<(u8, bool)> {
    match ch {
        '1'..='7' => Some((ch as u8 - b'0', shift)),
        '!' => Some((1, true)),
        '@' => Some((2, true)),
        '#' => Some((3, true)),
        '$' => Some((4, true)),
        '%' => Some((5, true)),
        '^' => Some((6, true)),
        '&' => Some((7, true)),
        _ => None,
    }
}

/// Punch (`1..7`) or stack/toggle (`Shift+1..7` / `!@#$%^&`) scale degree `degree_1_to_7` at cursor.
pub fn apply_phrase_degree_punch(
    lens: &mut LensController,
    ns: &NotesSpec,
    node_id: NodeId,
    scale: &ScaleSpec,
    total_ticks: u32,
    degree_1_to_7: u8,
    stack_chord: bool,
) -> LensKeyOutcome {
    let total = total_ticks.max(TICKS_PER_STEP);
    let cursor = lens.phrase_cursor_tick % total;
    let cursor_oct = ((i16::from(lens.phrase_cursor_midi) - i16::from(scale.root_midi))
        .div_euclid(12))
    .clamp(-4, 4) as i8;
    let target_midi = scale.degree_to_midi(i16::from(degree_1_to_7), 0, cursor_oct);

    let mut events = ns.events.clone();
    if let Some(idx) = find_focused_span_in_events(&events, cursor)
        .filter(|&i| events[i].start_tick == cursor || stack_chord)
    {
        let mut pitches = expand_note_span_midi_pitches(&events[idx], scale);
        if stack_chord {
            if let Some(pos) = pitches.iter().position(|&m| m == target_midi) {
                if pitches.len() > 1 {
                    pitches.remove(pos);
                }
            } else if pitches.len() < MAX_CHORD_TONES {
                pitches.push(target_midi);
                pitches.sort_unstable();
                pitches.dedup();
            }
        } else {
            pitches = vec![target_midi];
        }
        events[idx].notes = pitches.into_iter().map(PitchSpec::Midi).collect();
        lens.phrase_cursor_midi = target_midi;
        return LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
            node: node_id,
            events,
            coalesce_step: None,
        });
    }

    let dur = lens.phrase_grid_ticks.clamp(
        MIN_DUR_TICKS,
        total.saturating_sub(cursor).max(MIN_DUR_TICKS),
    );
    let mut span = NoteSpan::new(cursor, dur, PitchSpec::Midi(target_midi));
    if let Some((actual, normal)) = lens.phrase_tuplet_ratio {
        let idx = ((cursor / dur.max(1)) % u32::from(actual.max(1))) as u8;
        span.tuplet_group = Some(TupletGroup::new(actual, normal, idx));
    }
    let mut carved = carve_span_window(&events, cursor, cursor.saturating_add(dur));
    carved.push(span);
    carved.sort_by_key(|e| (e.start_tick, e.dur_tick));
    lens.phrase_cursor_midi = target_midi;
    LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events: carved,
        coalesce_step: None,
    })
}

/// Subdivide the focused span's actual `dur_tick` into `divisor` (`2..=5`) equal rational sub-spans,
/// stepping single-note pitches diatonically in scale and tagging `TupletGroup`.
/// Falls back to updating `phrase_grid_ticks` if no span exists at cursor.
pub fn apply_phrase_tuplet_split(
    lens: &mut LensController,
    ns: &NotesSpec,
    node_id: NodeId,
    scale: &ScaleSpec,
    total_ticks: u32,
    divisor: u8,
) -> LensKeyOutcome {
    lens.tuplet_split_prompt = false;
    if !(2..=5).contains(&divisor) {
        return LensKeyOutcome::Consumed;
    }
    lens.set_phrase_subdivision(divisor);

    let total = total_ticks.max(TICKS_PER_STEP);
    let cursor = lens.phrase_cursor_tick % total;
    let Some(idx) = find_focused_span_index(ns, cursor) else {
        return LensKeyOutcome::StatusToast(format!("Grid: {}", lens.phrase_grid_label()));
    };

    let target = ns.events[idx].clone();
    let n = u32::from(divisor);
    if target.dur_tick < MIN_DUR_TICKS.saturating_mul(n) {
        return LensKeyOutcome::StatusToast(format!(
            "Span too short ({}t) to split into ÷{divisor}",
            target.dur_tick
        ));
    }

    let base_dur = target.dur_tick / n;
    let normal_pow2: u8 = match divisor {
        2 => 2,
        3 => 2,
        4 => 4,
        _ => 4,
    };
    let melodic_contour: &[i16] = match divisor {
        2 => &[0, 1],
        3 => &[0, 1, 2],
        4 => &[0, 1, 2, 1],
        _ => &[0, 1, 2, 3, 2],
    };

    let orig_pitches = expand_note_span_midi_pitches(&target, scale);
    let is_chord = orig_pitches.len() >= 2;

    let mut events = ns.events.clone();
    events.remove(idx);

    for k in 0..divisor {
        let ku = u32::from(k);
        let sub_start = target.start_tick + ku * base_dur;
        let sub_dur = if k + 1 == divisor {
            target
                .start_tick
                .saturating_add(target.dur_tick)
                .saturating_sub(sub_start)
        } else {
            base_dur
        }
        .clamp(MIN_DUR_TICKS, MAX_DUR_TICKS);

        let sub_notes: Vec<PitchSpec> = if is_chord {
            orig_pitches.iter().copied().map(PitchSpec::Midi).collect()
        } else {
            let base_m = orig_pitches
                .first()
                .copied()
                .unwrap_or(lens.phrase_cursor_midi);
            let deg_step = melodic_contour.get(usize::from(k)).copied().unwrap_or(0);
            let stepped = step_midi_in_scale(base_m, deg_step, scale.root_midi, &scale.intervals);
            vec![PitchSpec::Midi(stepped)]
        };

        let mut sub = NoteSpan::chord(sub_start, sub_dur, sub_notes)
            .with_velocity(target.velocity)
            .with_tuplet(TupletGroup::new(divisor, normal_pow2, k));
        sub.probability = target.probability;
        sub.slide = target.slide;
        if k == 0 {
            sub.locks = target.locks.clone();
        }
        events.push(sub);
    }

    events.sort_by_key(|e| (e.start_tick, e.dur_tick));
    LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: None,
    })
}

/// True span-merging tie (`=` and `[t]` in Note Sculpt Radial): absorbs the next subsequent span's
/// duration into the focused span (`dur_tick = next_end - cur_start`) as a single Undo action.
pub fn apply_phrase_tie_merge(
    lens: &mut LensController,
    ns: &NotesSpec,
    node_id: NodeId,
    total_ticks: u32,
) -> LensKeyOutcome {
    let total = total_ticks.max(TICKS_PER_STEP);
    let cursor = lens.phrase_cursor_tick % total;
    let Some(idx) = find_focused_span_index(ns, cursor) else {
        return LensKeyOutcome::StatusToast("No note at cursor to tie".into());
    };
    if idx + 1 >= ns.events.len() {
        return LensKeyOutcome::StatusToast("At end of phrase — nothing right to tie".into());
    }

    let mut events = ns.events.clone();
    let next = events.remove(idx + 1);
    let cur = &mut events[idx];
    let next_end = next.start_tick.saturating_add(next.dur_tick);
    cur.dur_tick = next_end
        .saturating_sub(cur.start_tick)
        .clamp(MIN_DUR_TICKS, total.min(MAX_DUR_TICKS));
    cur.tie_next = false;
    cur.tuplet_group = None;

    LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: None,
    })
}

/// Apply an explicit [`PhraseVoicingOp`] to the span at `target_tick` (or cursor).
pub fn apply_phrase_voicing_op(
    ns: &NotesSpec,
    node_id: NodeId,
    target_tick: u32,
    fallback_midi: u8,
    grid_ticks: u32,
    scale: &ScaleSpec,
    op: PhraseVoicingOp,
) -> Option<Action> {
    let mut events = ns.events.clone();
    if let Some(idx) = find_focused_span_in_events(&events, target_tick) {
        let cur_pitches = expand_note_span_midi_pitches(&events[idx], scale);
        let root_midi = resolve_voicing_root_midi(&cur_pitches, fallback_midi);
        let next_pitches = build_voiced_pitches(&cur_pitches, root_midi, scale, op);
        events[idx].notes = next_pitches.into_iter().map(PitchSpec::Midi).collect();
        return Some(Action::SetNotesEvents {
            node: node_id,
            events,
            coalesce_step: None,
        });
    }

    let next_pitches = build_voiced_pitches(&[fallback_midi], fallback_midi, scale, op);
    let span = NoteSpan::chord(
        target_tick,
        grid_ticks.max(MIN_DUR_TICKS),
        next_pitches.into_iter().map(PitchSpec::Midi).collect(),
    );
    events.push(span);
    events.sort_by_key(|e| (e.start_tick, e.dur_tick));
    Some(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: None,
    })
}

/// Cycle `c` chord voicing on the focused span (`Single -> Triad -> 7th -> 9th -> Invert ↑ -> Single`),
/// or create a diatonic triad at cursor when empty.
pub fn cycle_phrase_chord_voicing(
    lens: &mut LensController,
    ns: &NotesSpec,
    node_id: NodeId,
    scale: &ScaleSpec,
    total_ticks: u32,
) -> LensKeyOutcome {
    let total = total_ticks.max(TICKS_PER_STEP);
    let cursor = lens.phrase_cursor_tick % total;
    let op = if let Some(idx) = find_focused_span_index(ns, cursor) {
        let cur_pitches = expand_note_span_midi_pitches(&ns.events[idx], scale);
        match cur_pitches.len() {
            0 | 1 => PhraseVoicingOp::Triad,
            2 | 3 => PhraseVoicingOp::Seventh,
            4 => PhraseVoicingOp::Ninth,
            _ => {
                let inverted = analyze_chord(&cur_pitches).is_some_and(|ca| ca.bass_pc.is_some());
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

    if let Some(action) = apply_phrase_voicing_op(
        ns,
        node_id,
        cursor,
        lens.phrase_cursor_midi,
        lens.phrase_grid_ticks,
        scale,
        op,
    ) {
        LensKeyOutcome::DispatchAction(action)
    } else {
        LensKeyOutcome::Consumed
    }
}

fn resolve_voicing_root_midi(pitches: &[u8], fallback_midi: u8) -> u8 {
    let Some(&lowest) = pitches.first() else {
        return fallback_midi;
    };
    if pitches.len() >= 2 {
        if let Some(ca) = analyze_chord(pitches) {
            if let Some(&matching) = pitches.iter().find(|&&m| m % 12 == ca.root_pc) {
                // Keep root near the lowest octave of the voicing.
                let oct_adjusted = if matching > lowest + 6 && matching >= 12 {
                    matching - 12
                } else {
                    matching
                };
                return oct_adjusted;
            }
        }
    }
    lowest
}

fn build_voiced_pitches(
    cur_pitches: &[u8],
    root_midi: u8,
    scale: &ScaleSpec,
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
                return inv;
            }
        }
    };
    let mut out: Vec<u8> = offsets
        .iter()
        .map(|&off| step_midi_in_scale(root_midi, off, scale.root_midi, &scale.intervals))
        .collect();
    out.sort_unstable();
    out.dedup();
    out.truncate(MAX_CHORD_TONES);
    out
}

/// Apply Neo-Riemannian `P`/`L`/`R` transformation across 1-note, 3-note, and 4+ note chords!
pub fn apply_phrase_plr_extended(
    ns: &NotesSpec,
    node_id: NodeId,
    cursor_tick: u32,
    scale: &ScaleSpec,
    op: NeoRiemannianOp,
) -> LensKeyOutcome {
    let Some(idx) = find_focused_span_index(ns, cursor_tick) else {
        return LensKeyOutcome::StatusToast("No note or chord at cursor for P/L/R".into());
    };
    let midi_pitches = expand_note_span_midi_pitches(&ns.events[idx], scale);
    let Some(transformed) = transform_midi_chord_plr(&midi_pitches, op) else {
        return LensKeyOutcome::StatusToast("Unable to apply P/L/R to current pitch set".into());
    };
    let mut events = ns.events.clone();
    events[idx].notes = transformed.into_iter().map(PitchSpec::Midi).collect();
    LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: None,
    })
}

/// Scale-aware diatonic transposition of the focused span (`degree_delta = ±1` for `k`/`j`,
/// `±7` for `K`/`J`). When no span is at `cursor_tick`, moves `lens.phrase_cursor_midi`.
pub fn transpose_focused_phrase_span(
    lens: &mut LensController,
    ns: &NotesSpec,
    node_id: NodeId,
    scale: &ScaleSpec,
    total_ticks: u32,
    degree_delta: i16,
    octave_mode: bool,
) -> LensKeyOutcome {
    let total = total_ticks.max(TICKS_PER_STEP);
    let cursor = lens.phrase_cursor_tick % total;

    // Only transpose an event if the cursor is on or inside that span.
    let active_idx = ns
        .events
        .iter()
        .position(|ev| ev.start_tick == cursor)
        .or_else(|| {
            ns.events.iter().position(|ev| {
                ev.start_tick <= cursor && cursor < ev.start_tick.saturating_add(ev.dur_tick)
            })
        });

    let Some(idx) = active_idx else {
        if octave_mode {
            if degree_delta > 0 {
                lens.phrase_cursor_midi = lens.phrase_cursor_midi.saturating_add(12).min(127);
            } else {
                lens.phrase_cursor_midi = lens.phrase_cursor_midi.saturating_sub(12);
            }
        } else {
            lens.phrase_cursor_midi = step_midi_in_scale(
                lens.phrase_cursor_midi,
                degree_delta,
                scale.root_midi,
                &scale.intervals,
            );
        }
        return LensKeyOutcome::Consumed;
    };

    let cur_pitches = expand_note_span_midi_pitches(&ns.events[idx], scale);
    let next_pitches: Vec<u8> = if octave_mode {
        let semitones: i16 = if degree_delta > 0 { 12 } else { -12 };
        let mut v: Vec<u8> = cur_pitches
            .iter()
            .map(|&m| (i16::from(m) + semitones).clamp(0, 127) as u8)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    } else {
        step_voicing_in_scale(&cur_pitches, degree_delta, scale)
    };

    if let Some(&first) = next_pitches.first() {
        lens.phrase_cursor_midi = first;
    }
    let mut events = ns.events.clone();
    events[idx].notes = next_pitches.into_iter().map(PitchSpec::Midi).collect();
    LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: Some(ns.events[idx].step_index()),
    })
}
