//! Musical pattern decoding (TB-303 degrees/slides/accents, TR-808 fixed MIDI & dynamic
//! alt voices, TR-909 accents & BPM-calibrated sub-step flams), content deduplication,
//! TB-303 transposition sharing (`Transform::Transpose`), and Global Shuffle (`Transform::Swing`).

use crate::calibration::{
    clamp_spec, drum_velocities, tr909_flam_offset, TB303_ACCENT_VEL, TB303_NORMAL_VEL,
    TR808_SELECTORS,
};
use crate::song::{Knob, Selector808, Tb303Pattern, Tb303Step, Tr808Pattern, Tr909Pattern};
use cadence_id::NodeId;
use cadence_model::material::node::{self, Body, Node, NodeName};
use cadence_model::material::nodes;
use cadence_model::material::transform::{NodeParam, Transform};
use cadence_model::project::{Draft, Edit};
use cadence_music::note::{Note, NoteGate, Offset, Tone, Velocity, Written};
use cadence_music::pitch::Pitch;
use cadence_notation::name;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::drum_keys;
use std::collections::{HashMap, HashSet};

/// Allocate a valid unique [`NodeName`] from arbitrary text without collisions.
pub(crate) fn alloc_unique_node_name(used: &mut HashSet<NodeName>, raw: &str) -> NodeName {
    let base = NodeName::salvaged(raw).unwrap_or(name!("Pattern"));
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = base.numbered(suffix);
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Next sounding boundary state following a slid TB-303 step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tb303NextStep {
    /// Followed by an active note: overlap past max swing (`1.52`) for smooth Mono+Legato glide.
    Note,
    /// Followed by a rest step inside an active pattern: sustain across the rest (`1.65` tie).
    Rest,
    /// Followed by device disable or non-looped song stop: trim cleanly (`1.05`).
    Stop,
}

/// Convert one TB-303 step into a Cadence [`Note`] (or `None` on a rest).
pub(crate) fn tb303_step_to_note(step: Tb303Step, next: Tb303NextStep) -> Option<Note> {
    if step.rest {
        return None;
    }
    let mut semitones = i16::from(step.note.get());
    if step.up {
        semitones += 12;
    }
    if step.down {
        semitones -= 12;
    }
    // Chromatic scale rooted at C2 (MIDI 36): Degree::place = number - 1, so number = semitones + 1.
    let degree = semitones + 1;
    let gate = if step.slide {
        match next {
            Tb303NextStep::Note => 1.52,
            Tb303NextStep::Rest => 1.65,
            Tb303NextStep::Stop => 1.05,
        }
    } else {
        0.52
    };
    let velocity = if step.accent {
        TB303_ACCENT_VEL
    } else {
        TB303_NORMAL_VEL
    };
    Some(Note::new(Tone {
        pitch: Pitch::degree(degree),
        velocity: Velocity::clamped(velocity),
        gate: NoteGate::clamped(gate),
    }))
}

pub(crate) fn tb303_pattern_to_written(pat: &Tb303Pattern) -> (u32, Written) {
    let len = pat.length.len();
    let mut written = Written::new();
    let mut notes: Vec<(u32, Note)> = Vec::with_capacity(len);
    for step_idx in 0..len {
        let Some(&step) = pat.steps.get(step_idx) else {
            break;
        };
        let next_idx = (step_idx + 1) % len;
        let next_is_rest = pat.steps.get(next_idx).is_none_or(|s| s.rest);
        let next = if next_is_rest {
            Tb303NextStep::Rest
        } else {
            Tb303NextStep::Note
        };
        if let Some(note) = tb303_step_to_note(step, next) {
            notes.push((step_idx as u32, note));
        }
    }
    written.extend(notes);
    (len as u32, written)
}

pub(crate) fn tb303_pattern_non_empty(pat: &Tb303Pattern) -> bool {
    pat.steps
        .get(..pat.length.len())
        .is_some_and(|slice| slice.iter().any(|s| !s.rest))
}

/// Map each TR-808 voice index (`0..11`: `BD, SD, LT, MT, HT, RS, CP, CB, CY, OH, CH`)
/// in canonical drum priority order to its fixed GM/Cadence MIDI note.
fn tr808_voice_midi_order(sel_mask: u8) -> [(usize, u8); 11] {
    let sel_key = |sel: Selector808| {
        let [first, ..] = TR808_SELECTORS;
        let spec = TR808_SELECTORS.get(sel.index()).copied().unwrap_or(first);
        if sel_mask & (1 << sel.index()) != 0 {
            spec.alt_key
        } else {
            spec.primary_key
        }
    };
    [
        (0, drum_keys::BD),
        (1, drum_keys::SD),
        (10, drum_keys::CH),
        (9, drum_keys::OH),
        (6, sel_key(Selector808::Clap)),
        (5, sel_key(Selector808::Rimshot)),
        (7, drum_keys::CB_OR_CR),
        (8, drum_keys::CY_OR_RD),
        (2, sel_key(Selector808::LowTom)),
        (3, sel_key(Selector808::MidTom)),
        (4, sel_key(Selector808::HighTom)),
    ]
}

/// Map each TR-909 voice index (`0..11`: `BD, SD, LT, MT, HT, RS, CP, CH, OH, CC, RC`)
/// in canonical drum priority order to its fixed GM/Cadence MIDI note.
const TR909_VOICE_MIDI_ORDER: [(usize, u8); 11] = [
    (0, drum_keys::BD),
    (1, drum_keys::SD),
    (7, drum_keys::CH),
    (8, drum_keys::OH),
    (6, drum_keys::CP),
    (5, drum_keys::RS),
    (9, drum_keys::CB_OR_CR),
    (10, drum_keys::CY_OR_RD),
    (2, drum_keys::LT),
    (3, drum_keys::MT),
    (4, drum_keys::HT),
];

pub(crate) fn tr808_pattern_non_empty(pat: &Tr808Pattern) -> bool {
    pat.steps
        .get(..pat.length.len())
        .is_some_and(|slice| slice.iter().any(|s| s.voices.iter().any(|v| v.is_hit())))
}

pub(crate) fn tr808_pattern_has_accent(pat: &Tr808Pattern) -> bool {
    pat.steps.get(..pat.length.len()).is_some_and(|slice| {
        slice
            .iter()
            .any(|s| s.accent && s.voices.iter().any(|v| v.is_hit()))
    })
}

pub(crate) fn tr909_pattern_non_empty(pat: &Tr909Pattern) -> bool {
    pat.steps
        .get(..pat.length.len())
        .is_some_and(|slice| slice.iter().any(|s| s.voices.iter().any(|v| v.is_hit())))
}

pub(crate) fn tr909_pattern_has_accent(pat: &Tr909Pattern) -> bool {
    pat.steps.get(..pat.length.len()).is_some_and(|slice| {
        slice.iter().any(|s| {
            let any_hit = s.voices.iter().any(|v| v.is_hit());
            (s.accent && any_hit) || s.voices.iter().any(|v| v.is_accent())
        })
    })
}

pub(crate) fn tr909_pattern_has_flam(pat: &Tr909Pattern) -> bool {
    pat.steps
        .get(..pat.length.len())
        .is_some_and(|slice| slice.iter().any(|s| s.voices.iter().any(|v| v.is_flam())))
}

/// Decode a TR-808 pattern into fixed [`Pitch::Midi`] notes inside a [`Written`] grid.
pub(crate) fn tr808_pattern_to_written(
    pat: &Tr808Pattern,
    sel_mask: u8,
    accent_knob: Knob,
) -> (u32, Written) {
    let order = tr808_voice_midi_order(sel_mask);
    let vels = drum_velocities(accent_knob);
    let len = pat.length.len();
    let mut notes: Vec<(u32, Note)> = Vec::with_capacity(len * 2);

    if let Some(steps) = pat.steps.get(..len) {
        for (step_idx, step) in steps.iter().enumerate() {
            let vel = if step.accent {
                vels.accent
            } else {
                vels.normal
            };
            for (voice_idx, key) in order {
                if step.voices.get(voice_idx).is_some_and(|v| v.is_hit()) {
                    notes.push((
                        step_idx as u32,
                        Note::new(Tone {
                            pitch: Pitch::Midi(MidiNote::nearest(i32::from(key))),
                            velocity: Velocity::clamped(vel),
                            gate: NoteGate::clamped(0.5),
                        }),
                    ));
                }
            }
        }
    }

    let mut written = Written::new();
    written.extend(notes);
    (len as u32, written)
}

/// Decode a TR-909 pattern into fixed [`Pitch::Midi`] notes inside a [`Written`] grid,
/// emitting both the on-step grace hit and BPM-calibrated sub-step main hit for flams.
pub(crate) fn tr909_pattern_to_written(
    pat: &Tr909Pattern,
    accent_knob: Knob,
    flam_knob: Knob,
    song_bpm: f64,
) -> (u32, Written) {
    let vels = drum_velocities(accent_knob);
    let flam_offset = Offset::clamped(tr909_flam_offset(flam_knob, song_bpm));
    let len = pat.length.len();
    let mut notes: Vec<(u32, Note)> = Vec::with_capacity(len * 2);

    if let Some(steps) = pat.steps.get(..len) {
        for (step_idx, step) in steps.iter().enumerate() {
            let s = step_idx as u32;
            // On-step hits (offset 0.0)
            for (voice_idx, key) in TR909_VOICE_MIDI_ORDER {
                let Some(&hit) = step.voices.get(voice_idx) else {
                    continue;
                };
                if !hit.is_hit() {
                    continue;
                }
                let vel = if hit.is_flam() {
                    if step.accent {
                        vels.flam_grace_accent
                    } else {
                        vels.flam_grace_normal
                    }
                } else if step.accent || hit.is_accent() {
                    vels.accent
                } else {
                    vels.normal
                };
                notes.push((
                    s,
                    Note::new(Tone {
                        pitch: Pitch::Midi(MidiNote::nearest(i32::from(key))),
                        velocity: Velocity::clamped(vel),
                        gate: NoteGate::clamped(0.5),
                    }),
                ));
            }
            // Delayed flam main hits at calibrated sub-step offset
            for (voice_idx, key) in TR909_VOICE_MIDI_ORDER {
                if step.voices.get(voice_idx).is_some_and(|v| v.is_flam()) {
                    let main_vel = if step.accent {
                        vels.accent
                    } else {
                        vels.normal
                    };
                    let mut note = Note::new(Tone {
                        pitch: Pitch::Midi(MidiNote::nearest(i32::from(key))),
                        velocity: Velocity::clamped(main_vel),
                        gate: NoteGate::clamped(0.5),
                    });
                    note.offset = flam_offset;
                    notes.push((s, note));
                }
            }
        }
    }

    let mut written = Written::new();
    written.extend(notes);
    (len as u32, written)
}

/// Detect whether `cand` is an exact constant-semitone transposition of an earlier TB-303
/// pattern `base` within `NodeParam::Transpose.spec().span()`.
fn find_303_transposition(
    base_len: u32,
    base: &Written,
    cand_len: u32,
    cand: &Written,
) -> Option<i16> {
    if base_len != cand_len || base.is_empty() {
        return None;
    }
    let span = NodeParam::Transpose.spec().span();
    let (low_st, high_st) = (span.low as i32, span.high as i32);

    let mut base_iter = base.notes();
    let mut cand_iter = cand.notes();
    let mut delta: Option<i32> = None;

    loop {
        match (base_iter.next(), cand_iter.next()) {
            (None, None) => break,
            (Some((sa, a)), Some((sb, b))) => {
                if sa != sb
                    || a.offset != b.offset
                    || a.condition != b.condition
                    || a.probability != b.probability
                    || a.retrigger != b.retrigger
                    || a.tones.len() != 1
                    || b.tones.len() != 1
                {
                    return None;
                }
                let ta = a.tones.lead();
                let tb = b.tones.lead();
                if ta.velocity != tb.velocity || ta.gate != tb.gate {
                    return None;
                }
                let (Pitch::Degree(da), Pitch::Degree(db)) = (ta.pitch, tb.pitch) else {
                    return None;
                };
                if da.accidental() != db.accidental() {
                    return None;
                }
                let d = i32::from(db.number()) - i32::from(da.number());
                if d == 0 || d < low_st || d > high_st {
                    return None;
                }
                match delta {
                    None => delta = Some(d),
                    Some(prev) if prev != d => return None,
                    Some(_) => {}
                }
            }
            _ => return None,
        }
    }
    delta.map(|d| d as i16)
}

struct MaterializedBase {
    is_303: bool,
    length_steps: u32,
    written: Written,
    base_node_id: NodeId,
    swing_node_id: Option<NodeId>,
    transposed_nodes: HashMap<(bool, i16), NodeId>,
    base_name: NodeName,
}

/// Deduplicating catalog of materialized musical [`Node`]s (`Notes`, `Swing`, `Transpose`).
pub(crate) struct NodeCatalog {
    bases: Vec<MaterializedBase>,
    swing_amount: f32,
    node_budget: usize,
}

impl NodeCatalog {
    pub(crate) fn new(swing_amount: f32, node_budget: usize) -> Self {
        let clamped_swing = clamp_spec(NodeParam::SwingAmount.spec(), swing_amount);
        Self {
            bases: Vec::new(),
            swing_amount: clamped_swing,
            node_budget,
        }
    }

    pub(crate) fn swing_amount(&self) -> f32 {
        self.swing_amount
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn materialize(
        &mut self,
        is_303: bool,
        pat_name: &str,
        length_steps: u32,
        written: Written,
        pat_shuffle: bool,
        draft: &mut Draft,
        used_names: &mut HashSet<NodeName>,
        next_node: &mut dyn FnMut() -> Option<NodeId>,
    ) -> Option<NodeId> {
        if written.is_empty() {
            return None;
        }
        let need_swing = pat_shuffle && self.swing_amount > 0.01;
        let current_nodes = draft.parts().nodes.len();

        // 1. Exact content duplicate match (including across 303A <-> 303B).
        let exact_match = self
            .bases
            .iter()
            .position(|b| b.length_steps == length_steps && b.written == written)
            .map(|idx| (idx, 0i16));

        // 2. Exact TB-303 constant-semitone transposition (`Transform::Transpose`).
        let matched = exact_match.or_else(|| {
            if !is_303 {
                return None;
            }
            self.bases.iter().enumerate().find_map(|(idx, b)| {
                if !b.is_303 {
                    return None;
                }
                find_303_transposition(b.length_steps, &b.written, length_steps, &written)
                    .map(|delta| (idx, delta))
            })
        });

        if let Some((base_idx, transpose)) = matched {
            let base = self.bases.get(base_idx)?;
            if transpose != 0 {
                if let Some(&existing_tx) = base.transposed_nodes.get(&(need_swing, transpose)) {
                    return Some(existing_tx);
                }
            }

            let need_new_swing = need_swing && base.swing_node_id.is_none();
            let need_new_tx = transpose != 0;
            let reserve = usize::from(need_new_swing) + usize::from(need_new_tx);
            if current_nodes + reserve > self.node_budget {
                return None;
            }

            let base_id = base.base_node_id;
            let base_label_str = base.base_name.as_str().to_string();
            let existing_swing = base.swing_node_id;

            let play_id = if need_swing {
                if let Some(sw_id) = existing_swing {
                    sw_id
                } else {
                    let sw_id = next_node()?;
                    let sw_name = if transpose == 0 {
                        alloc_unique_node_name(used_names, pat_name)
                    } else {
                        alloc_unique_node_name(used_names, &format!("{base_label_str} Swing"))
                    };
                    let sw_node = Node::new(
                        sw_id,
                        Some(sw_name),
                        Body::Apply {
                            transform: Transform::Swing {
                                amount: self.swing_amount,
                            },
                            bypassed: false,
                            main: base_id,
                            sides: Vec::new(),
                        },
                    )
                    .ok()?;
                    draft.apply(Edit::Nodes(nodes::Edit::Add(sw_node))).ok()?;
                    if let Some(entry) = self.bases.get_mut(base_idx) {
                        entry.swing_node_id = Some(sw_id);
                    }
                    sw_id
                }
            } else {
                // Promote unnamed base node to named now that a second consumer shares it.
                let unnamed = draft
                    .parts()
                    .nodes
                    .get(base_id)
                    .is_some_and(|n| n.name().is_none());
                if unnamed {
                    let label =
                        alloc_unique_node_name(used_names, &format!("{base_label_str} Base"));
                    let _ = draft.apply(Edit::Nodes(nodes::Edit::Node {
                        node: base_id,
                        edit: node::Edit::Rename(Some(label)),
                    }));
                }
                base_id
            };

            if transpose == 0 {
                return Some(play_id);
            }

            let tx_id = next_node()?;
            let tx_name = alloc_unique_node_name(used_names, pat_name);
            let tx_node = Node::new(
                tx_id,
                Some(tx_name),
                Body::Apply {
                    transform: Transform::Transpose {
                        semitones: transpose,
                    },
                    bypassed: false,
                    main: play_id,
                    sides: Vec::new(),
                },
            )
            .ok()?;
            draft.apply(Edit::Nodes(nodes::Edit::Add(tx_node))).ok()?;
            if let Some(entry) = self.bases.get_mut(base_idx) {
                entry
                    .transposed_nodes
                    .insert((need_swing, transpose), tx_id);
            }
            return Some(tx_id);
        }

        // Brand-new base Notes node (+ optional Swing wrapper).
        let reserve = 1 + usize::from(need_swing);
        if current_nodes + reserve > self.node_budget {
            return None;
        }

        let base_id = next_node()?;
        let (play_id, swing_id, base_name) = if need_swing {
            let inner = Node::new(
                base_id,
                None,
                Body::Notes {
                    length_steps,
                    written: written.clone(),
                },
            )
            .ok()?;
            draft.apply(Edit::Nodes(nodes::Edit::Add(inner))).ok()?;
            let sw_id = next_node()?;
            let sw_name = alloc_unique_node_name(used_names, pat_name);
            let sw_node = Node::new(
                sw_id,
                Some(sw_name.clone()),
                Body::Apply {
                    transform: Transform::Swing {
                        amount: self.swing_amount,
                    },
                    bypassed: false,
                    main: base_id,
                    sides: Vec::new(),
                },
            )
            .ok()?;
            draft.apply(Edit::Nodes(nodes::Edit::Add(sw_node))).ok()?;
            (sw_id, Some(sw_id), sw_name)
        } else {
            let name = alloc_unique_node_name(used_names, pat_name);
            let node = Node::new(
                base_id,
                Some(name.clone()),
                Body::Notes {
                    length_steps,
                    written: written.clone(),
                },
            )
            .ok()?;
            draft.apply(Edit::Nodes(nodes::Edit::Add(node))).ok()?;
            (base_id, None, name)
        };

        self.bases.push(MaterializedBase {
            is_303,
            length_steps,
            written,
            base_node_id: base_id,
            swing_node_id: swing_id,
            transposed_nodes: HashMap::new(),
            base_name,
        });
        Some(play_id)
    }
}
