//! Musical `NotesSpec` builders, fixed-MIDI drum decoding with sub-step TR-909 flams,
//! `TransformOp::Swing` groove wrapping, and `TransformOp::Transpose` TB-303 motif sharing.

use super::calibration::{
    norm_node_param, rbs_909_flam_micro, rbs_drum_velocities, RBS_303_ACCENT_VEL,
    RBS_303_NORMAL_VEL,
};
use super::controls::{TR808_SELECTOR_SPECS, TX_TRANSPOSE_PARAM_AMOUNT};
use super::model::{DrumPattern, Tb303Pattern, Tb303Step};
use super::RBS_STEPS_PER_BAR;
use anyhow::Result;
use cadence_core::graph::{
    ChordVoicing, InPort, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamTarget, PitchSpec,
    ProjectGraph, TransformOp, TransposeMode, WirePayload, MAX_BARS_PER_PATTERN, TICKS_PER_STEP,
};
use cadence_core::rack::drum_midi;
use std::collections::{HashMap, HashSet};

/// Allocate a printable node name (`<= 64` chars) that does not collide with `used_names`.
pub(super) fn alloc_unique_node_name(used_names: &mut HashSet<String>, base: &str) -> String {
    let trimmed: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(56)
        .collect::<String>()
        .trim()
        .to_string();
    let stem = if trimmed.is_empty() {
        "Node".to_string()
    } else {
        trimmed
    };
    if used_names.insert(stem.clone()) {
        return stem;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{stem} {suffix}");
        if used_names.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Next sounding boundary state following a slid TB-303 step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tb303NextStep {
    /// Followed by an active note: overlap past max Swing (`1.52`) for smooth Mono+Legato glide.
    Note,
    /// Followed by a rest inside an active pattern: authentic TB-303 2-step tie (`1.65`).
    Rest,
    /// Followed by device mute/disable or non-looped song stop: trim cleanly (`1.05`).
    Stop,
}

/// Convert a single TB-303 step into a [`NoteSpan`] (or `None` on a rest).
///
/// Uses `PitchSpec::Degree` (`degree = 1..=13`, `octave = up - down`) against the project's
/// 12-tone chromatic C2 (`root_midi = 36`) scale so `degree` is always nonzero and
/// `TransformOp::Transpose` transposes 303 motifs cleanly while leaving drum `PitchSpec::Midi` untouched.
pub(super) fn tb303_step_to_span(step: u16, s: Tb303Step, next: Tb303NextStep) -> Option<NoteSpan> {
    if s.rest {
        return None;
    }
    let degree = (s.note.min(12) + 1) as i8;
    let octave = i8::from(s.up) - i8::from(s.down);
    let gate = if s.slide {
        match next {
            Tb303NextStep::Note => 1.52,
            Tb303NextStep::Rest => 1.65,
            Tb303NextStep::Stop => 1.05,
        }
    } else {
        0.52
    };
    let velocity = if s.accent {
        RBS_303_ACCENT_VEL
    } else {
        RBS_303_NORMAL_VEL
    };
    let mut span = NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree,
            accidental: 0,
            octave,
            chord: ChordVoicing::Single,
        },
    )
    .with_gate_steps(gate)
    .with_velocity(velocity);
    span.slide = s.slide;
    Some(span)
}

pub(super) fn tb303_pattern_to_spans(pat: &Tb303Pattern) -> (u16, Vec<NoteSpan>) {
    let len = usize::from(pat.length.clamp(1, 16));
    let mut events = Vec::with_capacity(len);
    for (i, &s) in pat.steps[..len].iter().enumerate() {
        let next = if pat.steps[(i + 1) % len].rest {
            Tb303NextStep::Rest
        } else {
            Tb303NextStep::Note
        };
        if let Some(span) = tb303_step_to_span(i as u16, s, next) {
            events.push(span);
        }
    }
    (len as u16, events)
}

fn drum_col_to_midi(is_909: bool, sel_mask_808: u8) -> [(usize, u8); 11] {
    if is_909 {
        [
            (1, drum_midi::BD),
            (2, drum_midi::SD),
            (8, drum_midi::CH),
            (9, drum_midi::OH),
            (7, drum_midi::CP),
            (6, drum_midi::RS),
            (10, drum_midi::CB_OR_CR),
            (11, drum_midi::CY_OR_RD),
            (3, drum_midi::LT),
            (4, drum_midi::MT),
            (5, drum_midi::HT),
        ]
    } else {
        let sel_midi = |idx: usize| {
            let spec = TR808_SELECTOR_SPECS[idx];
            if sel_mask_808 & (1 << idx) != 0 {
                spec.alt_midi
            } else {
                spec.primary_midi
            }
        };
        [
            (1, drum_midi::BD),
            (2, drum_midi::SD),
            (11, drum_midi::CH),
            (10, drum_midi::OH),
            (7, sel_midi(4)),
            (6, sel_midi(3)),
            (8, drum_midi::CB_OR_CR),
            (9, drum_midi::CY_OR_RD),
            (3, sel_midi(0)),
            (4, sel_midi(1)),
            (5, sel_midi(2)),
        ]
    }
}

pub(super) fn drum_pattern_has_accent(pat: &DrumPattern, is_909: bool) -> bool {
    let len = usize::from(pat.length.clamp(1, 16));
    pat.steps[..len].iter().any(|row| {
        let has_hit = row[1..12].iter().any(|&v| v != 0);
        (row[0] != 0 && has_hit) || (is_909 && row[1..12].contains(&2))
    })
}

/// Decode a TR-808 or TR-909 drum pattern into fixed [`PitchSpec::Midi`] [`NoteSpan`]s,
/// preserving simultaneous multi-voice hits, global/per-voice accents, and BPM-calibrated
/// TR-909 sub-step flams (`960 PPQ` micro-offset ticks).
pub(super) fn drum_pattern_to_spans(
    pat: &DrumPattern,
    is_909: bool,
    sel_mask_808: u8,
    accent_knob: u8,
    flam_interval: u8,
    song_bpm: f64,
) -> (u16, Vec<NoteSpan>) {
    let col_to_midi = drum_col_to_midi(is_909, sel_mask_808);
    let vels = rbs_drum_velocities(accent_knob);
    let flam_micro = rbs_909_flam_micro(flam_interval, song_bpm);
    let len = usize::from(pat.length.clamp(1, 16));
    let max_ticks = (len as u32) * TICKS_PER_STEP;
    let mut events: Vec<NoteSpan> = Vec::with_capacity(len * 2);

    for (step_idx, row) in pat.steps[..len].iter().enumerate() {
        let step = step_idx as u16;
        let global_accent = row[0] != 0;

        for &(col, midi) in &col_to_midi {
            let v = row[col];
            if v == 0 {
                continue;
            }
            let vel = if is_909 && v >= 3 {
                if global_accent {
                    vels.flam_grace_accent
                } else {
                    vels.flam_grace_normal
                }
            } else if global_accent || (is_909 && v == 2) {
                vels.accent
            } else {
                vels.normal
            };
            events.push(
                NoteSpan::at_step(step, PitchSpec::Midi(midi))
                    .with_gate_steps(0.5)
                    .with_velocity(vel),
            );
        }

        if is_909 {
            for &(col, midi) in &col_to_midi {
                if row[col] >= 3 {
                    let main_vel = if global_accent {
                        vels.accent
                    } else {
                        vels.normal
                    };
                    let mut span = NoteSpan::at_step(step, PitchSpec::Midi(midi))
                        .with_gate_steps(0.5)
                        .with_velocity(main_vel);
                    span.set_micro_percent(flam_micro, max_ticks);
                    events.push(span);
                }
            }
        }
    }

    (len as u16, events)
}

/// Tile a short ReBirth pattern cycle (`cycle_steps` dividing `16`) to fill one full 4/4 bar
/// (`16` steps) so a 1-bar [`NotesSpec`] loops identically to hardware ReBirth.
pub(super) fn tile_single_cycle_to_bar(cycle_steps: u16, events: Vec<NoteSpan>) -> Vec<NoteSpan> {
    let bar_steps = RBS_STEPS_PER_BAR as u16;
    if cycle_steps == 0 || cycle_steps >= bar_steps || !bar_steps.is_multiple_of(cycle_steps) {
        return events;
    }
    let reps = usize::from(bar_steps / cycle_steps);
    let cycle_ticks = u32::from(cycle_steps) * TICKS_PER_STEP;
    let mut tiled = Vec::with_capacity(events.len() * reps);
    for rep in 0..reps {
        let offset = (rep as u32) * cycle_ticks;
        for ev in &events {
            let mut copy = ev.clone();
            copy.start_tick = copy.start_tick.saturating_add(offset);
            tiled.push(copy);
        }
    }
    tiled
}

pub(super) fn tb303_pattern_non_empty(pat: &Tb303Pattern) -> bool {
    let len = usize::from(pat.length.clamp(1, 16));
    pat.steps[..len].iter().any(|s| !s.rest)
}

pub(super) fn drum_pattern_non_empty(pat: &DrumPattern) -> bool {
    let len = usize::from(pat.length.clamp(1, 16));
    pat.steps[..len]
        .iter()
        .any(|row| row[1..12].iter().any(|&v| v != 0))
}

fn degree_semitones(pitch: PitchSpec) -> Option<i32> {
    match pitch {
        PitchSpec::Degree {
            degree,
            accidental,
            octave,
            chord: ChordVoicing::Single,
        } => Some((i32::from(degree) - 1) + i32::from(accidental) + i32::from(octave) * 12),
        _ => None,
    }
}

/// Detect whether `cand` is an exact constant-semitone transposition (`Δ ∈ -36..=36`, `Δ != 0`)
/// of `base` with identical tick timing, durations, slides, and accent velocities.
pub(super) fn find_303_transposition(
    base_bars: u16,
    base: &[NoteSpan],
    cand_bars: u16,
    cand: &[NoteSpan],
) -> Option<i16> {
    if base_bars != cand_bars || base.len() != cand.len() || base.is_empty() {
        return None;
    }
    let mut delta: Option<i32> = None;
    for (a, b) in base.iter().zip(cand.iter()) {
        if a.start_tick != b.start_tick
            || a.dur_tick != b.dur_tick
            || (a.velocity - b.velocity).abs() > 1e-5
            || (a.probability - b.probability).abs() > 1e-5
            || a.ratchet != b.ratchet
            || a.slide != b.slide
            || a.tie_next != b.tie_next
            || a.tuplet_group != b.tuplet_group
            || a.condition != b.condition
            || a.locks != b.locks
            || a.notes.len() != 1
            || b.notes.len() != 1
        {
            return None;
        }
        let (Some(sa), Some(sb)) = (degree_semitones(a.notes[0]), degree_semitones(b.notes[0]))
        else {
            return None;
        };
        let d = sb - sa;
        if d == 0 || !(-36..=36).contains(&d) {
            return None;
        }
        match delta {
            None => delta = Some(d),
            Some(prev) if prev != d => return None,
            Some(_) => {}
        }
    }
    delta.map(|d| d as i16)
}

#[inline]
pub(super) fn normalize_transpose_amount(semitones: i16) -> f32 {
    let sample = NodeBody::Transform(TransformOp::Transpose {
        amount: 0,
        mode: TransposeMode::Semitones,
    });
    norm_node_param(&sample, TX_TRANSPOSE_PARAM_AMOUNT, f32::from(semitones))
}

/// Handle returned when materializing a placed pattern chain for a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MaterializedChain {
    /// Root `NodeBody::Notes` generator activated via `Section.Activate -> ScoreActivate`.
    pub root_notes_id: NodeId,
    /// Index into this device's `DevicePatternCatalog::bases`.
    pub base_idx: usize,
    /// Semitone transposition delta relative to `bases[base_idx]` (`0` on base, `Δ` on transposed).
    pub transpose_delta: i16,
}

struct DeviceBaseChain {
    is_303: bool,
    need_swing: bool,
    length_bars: u16,
    events: Vec<NoteSpan>,
    root_notes_id: NodeId,
    pre_transpose_id: NodeId,
    terminal_events_id: NodeId,
    transpose_node_id: Option<NodeId>,
}

/// Per-device deduplicating catalog of `Notes` (`+ Swing` `+ Transpose`) event chains.
pub(super) struct DevicePatternCatalog {
    bases: Vec<DeviceBaseChain>,
    swing_amount: f32,
    node_budget: usize,
    wired_terminals: HashSet<NodeId>,
    /// Cached unplaced bank transpositions `(base_idx, semitones) -> tx_node_id` (not wired to live synth).
    unplaced_transpositions: HashMap<(usize, i16), NodeId>,
}

impl DevicePatternCatalog {
    pub(super) fn new(swing_amount: f32, node_budget: usize) -> Self {
        Self {
            bases: Vec::new(),
            swing_amount,
            node_budget,
            wired_terminals: HashSet::new(),
            unplaced_transpositions: HashMap::new(),
        }
    }

    /// Return the final downstream `terminal_events_id` for each independent base chain on this
    /// device that has not yet been wired to its target instrument.
    pub(super) fn take_unwired_terminals(&mut self) -> Vec<NodeId> {
        let mut out = Vec::new();
        for b in &self.bases {
            if self.wired_terminals.insert(b.terminal_events_id) {
                out.push(b.terminal_events_id);
            }
        }
        out
    }

    /// Canonical `SectionDelta::Pin` for `chain` once all placed transpositions on this device
    /// have been materialized (`0` semitones on base spans, `Δ` semitones on transposed spans).
    pub(super) fn resolve_transpose_pin(
        &self,
        chain: &MaterializedChain,
    ) -> Option<(ParamTarget, f32)> {
        let tx = self.bases.get(chain.base_idx)?.transpose_node_id?;
        Some((
            ParamTarget::node(tx, TX_TRANSPOSE_PARAM_AMOUNT),
            normalize_transpose_amount(chain.transpose_delta),
        ))
    }

    /// Materialize a section-placed pattern chain (sharing `Notes -> [Swing] -> Transpose` via
    /// `SectionDelta::Pin` when a TB-303 motif is transposed across sections on the same device).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn materialize_placed(
        &mut self,
        graph: &mut ProjectGraph,
        used_names: &mut HashSet<String>,
        is_303: bool,
        pat_name: &str,
        length_bars: u16,
        events: Vec<NoteSpan>,
        pat_shuffle: bool,
    ) -> Result<Option<MaterializedChain>> {
        if events.is_empty() {
            return Ok(None);
        }
        let length_bars = length_bars.clamp(1, MAX_BARS_PER_PATTERN);
        let need_swing = pat_shuffle && self.swing_amount > 0.01;

        // 1. Exact duplicate match on this device.
        if let Some(idx) = self.bases.iter().position(|b| {
            b.need_swing == need_swing && b.length_bars == length_bars && b.events == events
        }) {
            return Ok(Some(MaterializedChain {
                root_notes_id: self.bases[idx].root_notes_id,
                base_idx: idx,
                transpose_delta: 0,
            }));
        }

        // 2. TB-303 constant-semitone transposition match on this device: splice/reuse a single
        //    `TransformOp::Transpose { amount: 0 }` inline on the base chain and pin `Δ` per section!
        if is_303 {
            if let Some((idx, delta)) = self.bases.iter().enumerate().find_map(|(idx, b)| {
                if !b.is_303 || b.need_swing != need_swing {
                    return None;
                }
                find_303_transposition(b.length_bars, &b.events, length_bars, &events)
                    .map(|d| (idx, d))
            }) {
                if self.bases[idx].transpose_node_id.is_none() {
                    if graph.nodes().len() + 1 > self.node_budget {
                        return Ok(None);
                    }
                    let prev_term = self.bases[idx].pre_transpose_id;
                    let tx_name =
                        alloc_unique_node_name(used_names, &format!("{pat_name} Transpose"));
                    let tx_body = NodeBody::Transform(TransformOp::Transpose {
                        amount: 0,
                        mode: TransposeMode::Semitones,
                    });
                    // If `prev_term` was already wired downstream, splice inline; otherwise append.
                    let existing_down: Vec<cadence_core::graph::WireId> = graph
                        .wires()
                        .iter()
                        .filter_map(|(&wid, w)| {
                            (w.from == (prev_term, OutPort::Out)).then_some(wid)
                        })
                        .collect();
                    let tx = if let Some(&first_w) = existing_down.first() {
                        let (tx, _, _) = graph.splice_node(first_w, tx_name, tx_body)?;
                        for &other_w in &existing_down[1..] {
                            if let Some(orig) = graph.disconnect_wire(other_w) {
                                let _ =
                                    graph.connect_wire((tx, OutPort::Out), orig.to, orig.payload);
                            }
                        }
                        self.wired_terminals.insert(tx);
                        tx
                    } else {
                        let tx = graph.insert_node(tx_name, tx_body)?;
                        graph.connect_wire(
                            (prev_term, OutPort::Out),
                            (tx, InPort::MainIn),
                            WirePayload::events_default(),
                        )?;
                        tx
                    };
                    self.bases[idx].terminal_events_id = tx;
                    self.bases[idx].transpose_node_id = Some(tx);
                }
                return Ok(Some(MaterializedChain {
                    root_notes_id: self.bases[idx].root_notes_id,
                    base_idx: idx,
                    transpose_delta: delta,
                }));
            }
        }

        // 3. Brand-new `Notes` (+ optional `TransformOp::Swing`).
        let needed = 1 + usize::from(need_swing);
        if graph.nodes().len() + needed > self.node_budget {
            return Ok(None);
        }
        let notes_name = if need_swing {
            alloc_unique_node_name(used_names, &format!("{pat_name} Notes"))
        } else {
            alloc_unique_node_name(used_names, pat_name)
        };
        let root_notes_id = graph.insert_node(
            notes_name,
            NodeBody::Notes(NotesSpec {
                length_bars,
                events: events.clone(),
                ..NotesSpec::default()
            }),
        )?;
        let pre_transpose_id = if need_swing {
            let sw_name = alloc_unique_node_name(used_names, pat_name);
            let sw_id = graph.insert_node(
                sw_name,
                NodeBody::Transform(TransformOp::Swing {
                    amount: self.swing_amount,
                }),
            )?;
            graph.connect_wire(
                (root_notes_id, OutPort::Out),
                (sw_id, InPort::MainIn),
                WirePayload::events_default(),
            )?;
            sw_id
        } else {
            root_notes_id
        };

        let base_idx = self.bases.len();
        self.bases.push(DeviceBaseChain {
            is_303,
            need_swing,
            length_bars,
            events,
            root_notes_id,
            pre_transpose_id,
            terminal_events_id: pre_transpose_id,
            transpose_node_id: None,
        });
        Ok(Some(MaterializedChain {
            root_notes_id,
            base_idx,
            transpose_delta: 0,
        }))
    }

    /// Materialize an unplaced bank pattern (`A1..D8`) for browsing/auditioning without attaching
    /// parallel active branches onto placed `Notes` roots.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn materialize_unplaced_bank_slot(
        &mut self,
        graph: &mut ProjectGraph,
        used_names: &mut HashSet<String>,
        is_303: bool,
        pat_name: &str,
        length_bars: u16,
        events: Vec<NoteSpan>,
        pat_shuffle: bool,
    ) -> Result<Option<NodeId>> {
        if events.is_empty() {
            return Ok(None);
        }
        let length_bars = length_bars.clamp(1, MAX_BARS_PER_PATTERN);
        let need_swing = pat_shuffle && self.swing_amount > 0.01;
        if let Some(b) = self.bases.iter().find(|b| {
            b.need_swing == need_swing && b.length_bars == length_bars && b.events == events
        }) {
            return Ok(Some(b.terminal_events_id));
        }
        if is_303 {
            if let Some((idx, delta)) = self.bases.iter().enumerate().find_map(|(idx, b)| {
                if !b.is_303 || b.need_swing != need_swing {
                    return None;
                }
                find_303_transposition(b.length_bars, &b.events, length_bars, &events)
                    .map(|d| (idx, d))
            }) {
                if let Some(&existing) = self.unplaced_transpositions.get(&(idx, delta)) {
                    return Ok(Some(existing));
                }
                if graph.nodes().len() + 1 > self.node_budget {
                    return Ok(None);
                }
                // Connect from the base chain's pre-transpose output (`Swing` when shuffled, else
                // `Notes`) into an unactivated/unwired `Transform(Transpose { amount: delta })`!
                let src = self.bases[idx].pre_transpose_id;
                let tx_name = alloc_unique_node_name(used_names, pat_name);
                let tx_id = graph.insert_node(
                    tx_name,
                    NodeBody::Transform(TransformOp::Transpose {
                        amount: delta,
                        mode: TransposeMode::Semitones,
                    }),
                )?;
                graph.connect_wire(
                    (src, OutPort::Out),
                    (tx_id, InPort::MainIn),
                    WirePayload::events_default(),
                )?;
                self.unplaced_transpositions.insert((idx, delta), tx_id);
                return Ok(Some(tx_id));
            }
        }
        // Unplaced independent pattern: create `Notes` (+ `Swing`), registered on `self.bases`
        // so `take_unwired_terminals` wires it to the synth/kit (silent until activated!).
        Ok(self
            .materialize_placed(
                graph,
                used_names,
                is_303,
                pat_name,
                length_bars,
                events,
                pat_shuffle,
            )?
            .map(|c| self.bases[c.base_idx].terminal_events_id))
    }
}
