//! Musical node builders, fixed-MIDI drum decoding with sub-step TR-909 flams,
//! content deduplication, and TB-303 transposition sharing via `TransformOp::Transpose`.

use super::calibration::{
    rbs_909_flam_offset, rbs_drum_velocities, RBS_303_ACCENT_VEL, RBS_303_NORMAL_VEL,
};
use super::controls::TR808_SELECTOR_SPECS;
use super::model::{DrumPattern, Tb303Pattern, Tb303Step};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{Node, NodeBody, TransformOp};
use cadence_core::music::{NoteEvent, Pitch};
use cadence_core::rack::drum_midi;
use std::collections::{HashMap, HashSet};

/// Allocate a node name that does not collide with any existing named node in `used_names`.
pub(super) fn alloc_unique_node_name(used_names: &mut HashSet<String>, base: &str) -> String {
    if used_names.insert(base.to_string()) {
        return base.to_string();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base} {suffix}");
        if used_names.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Next sounding boundary state following a slid TB-303 step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tb303NextStep {
    /// Followed by an active note on the next step: overlap past max Swing (`1.52`) for smooth Mono+Legato glide.
    Note,
    /// Followed by a rest step inside an active pattern (`F~ .`): authentic TB-303 2-step tie (`1.65`)
    /// sustaining across the rest step and releasing cleanly before step `i + 2`.
    Rest,
    /// Followed by device mute/disable or non-looped song stop: trim cleanly (`1.05`) so audio doesn't bleed.
    Stop,
}

/// Convert a single TB-303 step into a Cadence [`NoteEvent`] (or `None` on a rest),
/// given what follows on the next step.
pub(super) fn tb303_step_to_event(
    step: u32,
    s: Tb303Step,
    next: Tb303NextStep,
) -> Option<NoteEvent> {
    if s.rest {
        return None;
    }
    let mut semitones = i16::from(s.note);
    if s.up {
        semitones += 12;
    }
    if s.down {
        semitones -= 12;
    }
    // Chromatic scale from C2 (MIDI 36): `pitch_midi` subtracts 1 from every degree
    // (including negative/zero down-octave degrees), so `degree = semitones + 1`.
    let degree = semitones + 1;
    // On a slid step:
    // - into another note: extend past max Swing offset (0.45) for smooth Mono+Legato glide (`1.52`);
    // - into a rest (`Note+Slide` + `Rest`): sustain across the rest step (`1.65`, classic TB-303 tie)
    //   while releasing well before step `i + 2` (even when `i` is swung);
    // - into a device disable or song stop: release cleanly at `1.05`.
    // On a non-slide step, keep gate < 1.0 - max_swing (0.55) so consecutive swung notes retrigger cleanly.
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
    Some(
        NoteEvent::degree(step, degree)
            .with_velocity(Velocity::clamped(velocity))
            .with_gate(NoteGate::clamped(gate)),
    )
}

pub(super) fn tb303_pattern_to_notes(pat: &Tb303Pattern) -> (u32, Vec<NoteEvent>) {
    let len = usize::from(pat.length.clamp(1, 16));
    let mut events = Vec::with_capacity(len);
    for (i, &s) in pat.steps[..len].iter().enumerate() {
        let next = if pat.steps[(i + 1) % len].rest {
            Tb303NextStep::Rest
        } else {
            Tb303NextStep::Note
        };
        if let Some(ev) = tb303_step_to_event(i as u32, s, next) {
            events.push(ev);
        }
    }
    (len as u32, events)
}

/// Map each ReBirth drum pattern voice column to its fixed GM/Cadence kit MIDI note.
/// Drum hits use [`Pitch::Midi`] so imported kits remain immune to song key, harmony,
/// and transposition changes.
fn drum_col_to_midi(is_909: bool, sel_mask_808: u8) -> [(usize, u8); 11] {
    if is_909 {
        // 909 cols: 0=AC, 1=BD, 2=SD, 3=LT, 4=MT, 5=HT, 6=RS, 7=CP, 8=CH, 9=OH, 10=CC, 11=RC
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
        // 808 cols: 0=AC, 1=BD, 2=SD, 3=LT, 4=MT, 5=HT, 6=RS, 7=CP, 8=CB, 9=CY, 10=OH, 11=CH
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

/// Decode a TR-808 or TR-909 drum pattern directly into a single flat `NodeBody::Notes`
/// event list using fixed [`Pitch::Midi`] pitches.
///
/// All simultaneous drum voices (`1..=11`) live directly in the step slot with zero
/// overflow stacking, and TR-909 flam triggers (`step[col] >= 3`) emit both the on-step
/// grace hit (`offset = 0.0`) and the delayed main hit at BPM-calibrated sub-step offset
/// `rbs_909_flam_offset(flam_interval, song_bpm)`.
pub(super) fn drum_pattern_to_notes(
    pat: &DrumPattern,
    is_909: bool,
    sel_mask_808: u8,
    accent_knob: u8,
    flam_interval: u8,
    song_bpm: f64,
) -> (u32, Vec<NoteEvent>) {
    let col_to_midi = drum_col_to_midi(is_909, sel_mask_808);
    let vels = rbs_drum_velocities(accent_knob);
    let flam_offset = rbs_909_flam_offset(flam_interval, song_bpm);
    let len = usize::from(pat.length.clamp(1, 16));
    let mut events: Vec<NoteEvent> = Vec::with_capacity(len * 2);

    for (step_idx, row) in pat.steps[..len].iter().enumerate() {
        let step = step_idx as u32;
        let global_accent = row[0] != 0;

        // 1. On-step hits (offset = 0.0) in canonical drum voice priority order.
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
                NoteEvent::midi(step, midi)
                    .with_velocity(Velocity::clamped(vel))
                    .with_gate(NoteGate::clamped(0.5)),
            );
        }

        // 2. TR-909 delayed flam main hits at calibrated sub-step offset.
        if is_909 {
            for &(col, midi) in &col_to_midi {
                if row[col] >= 3 {
                    let main_vel = if global_accent {
                        vels.accent
                    } else {
                        vels.normal
                    };
                    events.push(
                        NoteEvent::midi(step, midi)
                            .with_offset(flam_offset)
                            .expect("clamped 909 flam offset")
                            .with_velocity(Velocity::clamped(main_vel))
                            .with_gate(NoteGate::clamped(0.5)),
                    );
                }
            }
        }
    }

    (len as u32, events)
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

/// Detect whether `cand` is an exact constant-semitone transposition (`Δ ∈ -36..=36`, `Δ != 0`)
/// of an earlier TB-303 pattern `base` with identical length, step positions, offsets,
/// velocities, gates/slides, conditions, probabilities, retriggers, and chords.
/// Since `.rbs` projects use chromatic `0..12` degrees, `degree` delta equals exact
/// semitone transposition (`TransformOp::Transpose { semitones: Δ }`).
fn find_303_transposition(
    base_len: u32,
    base: &[NoteEvent],
    cand_len: u32,
    cand: &[NoteEvent],
) -> Option<i16> {
    if base_len != cand_len || base.len() != cand.len() || base.is_empty() {
        return None;
    }
    let mut delta: Option<i32> = None;
    for (a, b) in base.iter().zip(cand.iter()) {
        if a.step != b.step
            || a.offset() != b.offset()
            || a.velocity != b.velocity
            || a.gate != b.gate
            || a.condition != b.condition
            || a.probability() != b.probability()
            || a.retrigger() != b.retrigger()
            || a.chord() != b.chord()
        {
            return None;
        }
        let (
            Pitch::Degree {
                degree: from,
                accidental: from_accidental,
            },
            Pitch::Degree {
                degree: to,
                accidental: to_accidental,
            },
        ) = (a.pitch, b.pitch)
        else {
            return None;
        };
        if from_accidental != to_accidental {
            return None;
        }
        let d = i32::from(to) - i32::from(from);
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

struct MaterializedBase {
    is_303: bool,
    length_steps: u32,
    events: Vec<NoteEvent>,
    base_node_id: u64,
    swing_node_id: Option<u64>,
    /// Cached `TransformOp::Transpose` wrappers keyed by `(need_swing, semitones)` so
    /// identical transposed motifs (including across 303A <-> 303B) share one node.
    transposed_nodes: HashMap<(bool, i16), u64>,
    base_name: String,
}

/// Deduplicating catalog of materialized musical [`Node`]s (`Notes`, `Swing`, `Transpose`).
pub(super) struct NodeCatalog {
    bases: Vec<MaterializedBase>,
    swing_amount: f32,
    node_budget: usize,
}

impl NodeCatalog {
    pub(super) fn new(swing_amount: f32, node_budget: usize) -> Self {
        Self {
            bases: Vec::new(),
            swing_amount,
            node_budget,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn materialize_node(
        &mut self,
        is_303: bool,
        pat_name: String,
        length_steps: u32,
        events: Vec<NoteEvent>,
        pat_shuffle: bool,
        nodes: &mut Vec<Node>,
        used_names: &mut HashSet<String>,
        fresh: &mut dyn FnMut() -> u64,
    ) -> Option<u64> {
        // Skip completely silent patterns to keep the arrangement & launchpads clean.
        if events.is_empty() {
            return None;
        }
        let need_swing = pat_shuffle && self.swing_amount > 0.01;

        // 1. Exact duplicate match (including across 303A <-> 303B).
        let exact_match = self
            .bases
            .iter()
            .position(|b| b.length_steps == length_steps && b.events == events)
            .map(|idx| (idx, 0i16));

        // 2. Exact TB-303 constant-semitone transposition (`TransformOp::Transpose`).
        let matched = exact_match.or_else(|| {
            if !is_303 {
                return None;
            }
            self.bases.iter().enumerate().find_map(|(idx, b)| {
                if !b.is_303 {
                    return None;
                }
                find_303_transposition(b.length_steps, &b.events, length_steps, &events)
                    .map(|delta| (idx, delta))
            })
        });

        if let Some((base_idx, transpose)) = matched {
            if transpose != 0 {
                if let Some(&existing_tx) = self.bases[base_idx]
                    .transposed_nodes
                    .get(&(need_swing, transpose))
                {
                    return Some(existing_tx);
                }
            }

            let need_new_swing = need_swing && self.bases[base_idx].swing_node_id.is_none();
            let need_new_tx = transpose != 0;
            let reserve = usize::from(need_new_swing) + usize::from(need_new_tx);
            if nodes.len() + reserve > self.node_budget {
                return None;
            }

            let play_id = if need_swing {
                if let Some(sw_id) = self.bases[base_idx].swing_node_id {
                    sw_id
                } else {
                    let sw_id = fresh();
                    let base_id = self.bases[base_idx].base_node_id;
                    let sw_label = if transpose == 0 {
                        alloc_unique_node_name(used_names, &pat_name)
                    } else {
                        alloc_unique_node_name(
                            used_names,
                            &format!("{} Swing", self.bases[base_idx].base_name),
                        )
                    };
                    nodes.push(Node::named(
                        sw_id,
                        sw_label,
                        NodeBody::Apply {
                            op: TransformOp::Swing {
                                amount: self.swing_amount,
                            },
                            bypassed: false,
                            main: base_id,
                            side: Vec::new(),
                        },
                    ));
                    self.bases[base_idx].swing_node_id = Some(sw_id);
                    sw_id
                }
            } else {
                let base_id = self.bases[base_idx].base_node_id;
                // If the base Notes node was created unnamed inside a single-consumer Swing chain,
                // name it cleanly now that a second consumer points at it.
                if let Some(base_node) = nodes.iter_mut().find(|n| n.id == base_id) {
                    if !base_node.is_named() {
                        let label = alloc_unique_node_name(
                            used_names,
                            &format!("{} Base", self.bases[base_idx].base_name),
                        );
                        base_node.name = Some(label);
                    }
                }
                base_id
            };

            if transpose == 0 {
                return Some(play_id);
            }

            let tx_id = fresh();
            let tx_name = alloc_unique_node_name(used_names, &pat_name);
            nodes.push(Node::named(
                tx_id,
                tx_name,
                NodeBody::Apply {
                    op: TransformOp::Transpose {
                        semitones: transpose,
                    },
                    bypassed: false,
                    main: play_id,
                    side: Vec::new(),
                },
            ));
            self.bases[base_idx]
                .transposed_nodes
                .insert((need_swing, transpose), tx_id);
            return Some(tx_id);
        }

        // Brand-new base Notes node (+ optional Swing wrapper).
        let reserve = 1 + usize::from(need_swing);
        if nodes.len() + reserve > self.node_budget {
            return None;
        }

        let base_id = fresh();
        let (play_id, swing_id, base_name) = if need_swing {
            // Keep the inner Notes node unnamed while only Swing points at it (renders inline
            // in the chain without cluttering the Bank; promoted to named if shared later).
            nodes.push(Node::new(
                base_id,
                NodeBody::Notes {
                    length_steps,
                    events: events.clone(),
                },
            ));
            let sw_id = fresh();
            let sw_name = alloc_unique_node_name(used_names, &pat_name);
            nodes.push(Node::named(
                sw_id,
                sw_name.clone(),
                NodeBody::Apply {
                    op: TransformOp::Swing {
                        amount: self.swing_amount,
                    },
                    bypassed: false,
                    main: base_id,
                    side: Vec::new(),
                },
            ));
            (sw_id, Some(sw_id), sw_name)
        } else {
            let name = alloc_unique_node_name(used_names, &pat_name);
            nodes.push(Node::named(
                base_id,
                name.clone(),
                NodeBody::Notes {
                    length_steps,
                    events: events.clone(),
                },
            ));
            (base_id, None, name)
        };

        self.bases.push(MaterializedBase {
            is_303,
            length_steps,
            events,
            base_node_id: base_id,
            swing_node_id: swing_id,
            transposed_nodes: HashMap::new(),
            base_name,
        });
        Some(play_id)
    }
}
