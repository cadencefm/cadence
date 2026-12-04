//! Element-level Lens Sculpt radials (`e` on `NoteSpan`, `CurvePoint`, and `Sampler` Slice)
//! with composable `<= 8`-petal sub-rings plus normalized value readers.

use super::{
    CurvePointSculptField, NoteSculptField, PetalRole, PetalTag, RadialEffect, RadialKind,
    RadialPetal, RadialSession, SculptSubject, SculptTarget, SheetRequest, SliceSculptField,
    SubRingKind,
};
use crate::action::SampleBufferOp;
use crate::lens::{
    PhraseVoicingOp, WAVEFORM_GRID_SLICE_DIVISIONS, WAVEFORM_TRANSIENT_MAX_SLICES,
    WAVEFORM_TRANSIENT_MIN_GAP_MS, WAVEFORM_TRANSIENT_SENSITIVITY,
};
use cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS;
use cadence_core::graph::{
    ChordVoicing, NodeBody, NodeId, PitchSpec, Project, SafeTag, SegmentShape, ValueScale,
    TICKS_PER_STEP,
};
use cadence_core::music::{
    analyze_chord, DEFAULT_GATE, DEFAULT_VELOCITY, MAX_GATE_STEPS, MIN_GATE_STEPS,
};

const CHORD_VOICING_LABELS: &[&str] = &[
    "Single",
    "Fifth",
    "Triad",
    "Triad Inv1",
    "Triad Inv2",
    "Seventh",
    "Ninth",
    "Spread",
];
const SEGMENT_SHAPE_LABELS: &[&str] = &["Hold", "Linear", "Smooth", "Exp"];
const LOOP_MODE_LABELS: &[&str] = &["One-Shot / Off", "Forward Loop", "Ping-Pong"];
const PITCH_MODE_LABELS: &[&str] = &["Trigger", "MIDI", "Degree"];

/// Build `e` Note / Phrase Event Radial (`<= 8` petals) working uniformly across BOTH
/// `PitchSpec::Midi` and `PitchSpec::Degree` spans:
/// `[c] Voicing ▸`, `[a] Articulation ▸`, `[d] Split Tuplet ▸`, `[m] Pitch & Mode ▸`,
/// `[n] Param Locks`, `[t] Tie Merge`, `[x] Clear`.
pub fn build_note_sculpt_radial(
    node: NodeId,
    step: u16,
    pitch: PitchSpec,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    build_note_sculpt_radial_at_tick(node, u32::from(step) * TICKS_PER_STEP, step, pitch, anchor)
}

/// Build `e` Phrase Event Radial anchored at exact rational `tick` (`960 PPQ`).
pub fn build_note_sculpt_radial_at_tick(
    node: NodeId,
    tick: u32,
    step: u16,
    pitch: PitchSpec,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let petals =
        vec![
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::C),
                label: "Voicing ▸".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::PhraseVoicing {
                    node,
                    tick,
                })),
            },
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::A),
                label: "Articulation ▸".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(
                    SubRingKind::PhraseArticulation { node, step, pitch },
                )),
            },
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::D),
                label: "Split Tuplet ▸".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(
                    SubRingKind::PhraseSplitTuplet { node, tick },
                )),
            },
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::M),
                label: "Pitch & Mode ▸".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::NotePitchChords {
                    node,
                    step,
                    pitch,
                })),
            },
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::N),
                label: "Param Locks".into(),
                role: PetalRole::Action(RadialEffect::OpenNoteLocks { node, step, pitch }),
            },
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::T),
                label: "Tie Merge".into(),
                role: PetalRole::Action(RadialEffect::PhraseTieMerge { node, tick }),
            },
            RadialPetal {
                tag: PetalTag::Safe(SafeTag::X),
                label: "Clear".into(),
                role: PetalRole::Action(RadialEffect::PhraseClearNote { node, tick }),
            },
        ];
    RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Note { node, step, pitch }),
        format!("Note · Step {}", step + 1),
        anchor,
        petals,
    )
}

/// Build `[c] Voicing ▸` sub-ring (`Single`, `Triad`, `7th`, `9th`, `Invert ↑`).
pub fn build_phrase_voicing_subring(
    node: NodeId,
    tick: u32,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mk = |tag: SafeTag, label: &str, op: PhraseVoicingOp| RadialPetal {
        tag: PetalTag::Safe(tag),
        label: label.into(),
        role: PetalRole::Action(RadialEffect::PhraseApplyVoicing { node, tick, op }),
    };
    let petals = vec![
        mk(SafeTag::S, "Single", PhraseVoicingOp::Single),
        mk(SafeTag::T, "Triad", PhraseVoicingOp::Triad),
        mk(SafeTag::V, "7th", PhraseVoicingOp::Seventh),
        mk(SafeTag::N, "9th", PhraseVoicingOp::Ninth),
        mk(SafeTag::I, "Invert ↑", PhraseVoicingOp::InvertUp),
    ];
    RadialSession::new(RadialKind::SubRing, "Voicing", anchor, petals)
}

/// Build `[a] Articulation ▸` sub-ring (`Velocity`, `Gate`, `Probability`, `Ratchet`, `Slide`).
pub fn build_phrase_articulation_subring(
    node: NodeId,
    step: u16,
    pitch: PitchSpec,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mk = |tag: SafeTag, label: &str, field: NoteSculptField, scale: ValueScale, def: f32| {
        RadialPetal {
            tag: PetalTag::Safe(tag),
            label: label.into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Note {
                    node,
                    step,
                    pitch,
                    field,
                },
                scale,
                default_norm: def,
                modulatable: false,
            },
        }
    };
    let petals = vec![
        mk(
            SafeTag::V,
            "Velocity",
            NoteSculptField::Velocity,
            ValueScale::Percent { bipolar: false },
            DEFAULT_VELOCITY,
        ),
        mk(
            SafeTag::G,
            "Gate",
            NoteSculptField::Gate,
            ValueScale::Linear {
                min: MIN_GATE_STEPS,
                max: MAX_GATE_STEPS,
                step: 0.25,
                unit: "steps",
            },
            (DEFAULT_GATE - MIN_GATE_STEPS) / (MAX_GATE_STEPS - MIN_GATE_STEPS),
        ),
        mk(
            SafeTag::P,
            "Probability",
            NoteSculptField::Probability,
            ValueScale::Percent { bipolar: false },
            1.0,
        ),
        mk(
            SafeTag::R,
            "Ratchet",
            NoteSculptField::Ratchet,
            ValueScale::Linear {
                min: 1.0,
                max: 8.0,
                step: 1.0,
                unit: "x",
            },
            0.0,
        ),
        mk(
            SafeTag::S,
            "Slide",
            NoteSculptField::Slide,
            ValueScale::Bool,
            0.0,
        ),
    ];
    RadialSession::new(RadialKind::SubRing, "Articulation", anchor, petals)
}

/// Build `[d] Split Tuplet ▸` sub-ring (`÷2`, `÷3`, `÷4`, `÷5`).
pub fn build_phrase_split_tuplet_subring(
    node: NodeId,
    tick: u32,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mk = |tag: SafeTag, label: &str, divisor: u8| RadialPetal {
        tag: PetalTag::Safe(tag),
        label: label.into(),
        role: PetalRole::Action(RadialEffect::PhraseSplitTuplet {
            node,
            tick,
            divisor,
        }),
    };
    let petals = vec![
        mk(SafeTag::D, "÷2 Duplet", 2),
        mk(SafeTag::T, "÷3 Triplet", 3),
        mk(SafeTag::F, "÷4 Four", 4),
        mk(SafeTag::Q, "÷5 Quintuplet", 5),
    ];
    RadialSession::new(RadialKind::SubRing, "Split Tuplet", anchor, petals)
}

/// Build composable `Pitch & Mode ▸` sub-ring for `NoteSpan` sculpting (5 petals).
pub fn build_note_pitch_chords_subring(
    node: NodeId,
    step: u16,
    pitch: PitchSpec,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mk = |tag: SafeTag, label: &str, field: NoteSculptField, scale: ValueScale, def: f32| {
        RadialPetal {
            tag: PetalTag::Safe(tag),
            label: label.into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Note {
                    node,
                    step,
                    pitch,
                    field,
                },
                scale,
                default_norm: def,
                modulatable: false,
            },
        }
    };
    let petals = vec![
        mk(
            SafeTag::C,
            "Chord Voicing",
            NoteSculptField::ChordVoicing,
            ValueScale::Choice(CHORD_VOICING_LABELS),
            0.0,
        ),
        mk(
            SafeTag::O,
            "Octave",
            NoteSculptField::Octave,
            ValueScale::Linear {
                min: -5.0,
                max: 5.0,
                step: 1.0,
                unit: "oct",
            },
            0.5,
        ),
        mk(
            SafeTag::T,
            "Pitch Mode",
            NoteSculptField::PitchMode,
            ValueScale::Choice(PITCH_MODE_LABELS),
            0.5,
        ),
        mk(
            SafeTag::D,
            "Scale Degree",
            NoteSculptField::Degree,
            ValueScale::Linear {
                min: -14.0,
                max: 14.0,
                step: 1.0,
                unit: "deg",
            },
            15.0 / 28.0,
        ),
        mk(
            SafeTag::M,
            "Micro-Timing",
            NoteSculptField::Micro,
            ValueScale::Linear {
                min: -45.0,
                max: 45.0,
                step: 5.0,
                unit: "%",
            },
            0.5,
        ),
    ];
    RadialSession::new(RadialKind::SubRing, "Pitch & Mode", anchor, petals)
}

/// Build `e` Breakpoint Radial inside `CurveCanvas` / `AdsrCurve`.
pub fn build_curve_point_radial(
    project: &Project,
    node: NodeId,
    index: usize,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let NodeBody::Curve(curve) = &project.graph.node(node)?.body else {
        return None;
    };
    let (vmin, vmax) = curve.domain.value_bounds();
    let max_step = f32::from(curve.length_steps.max(1));
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::V),
            label: "Value".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::CurvePoint {
                    node,
                    index,
                    field: CurvePointSculptField::Value,
                },
                scale: ValueScale::Linear {
                    min: vmin,
                    max: vmax,
                    step: 0.05,
                    unit: "",
                },
                default_norm: (0.0 - vmin) / (vmax - vmin).max(1e-4),
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "Step Pos".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::CurvePoint {
                    node,
                    index,
                    field: CurvePointSculptField::StepPos,
                },
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: max_step,
                    step: 0.25,
                    unit: "steps",
                },
                default_norm: 0.0,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Shape".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::CurvePoint {
                    node,
                    index,
                    field: CurvePointSculptField::Shape,
                },
                scale: ValueScale::Choice(SEGMENT_SHAPE_LABELS),
                default_norm: 0.0,
                modulatable: false,
            },
        },
    ];
    Some(RadialSession::new(
        RadialKind::Sculpt(SculptSubject::CurvePoint { node, index }),
        format!("Curve Point #{}", index + 1),
        anchor,
        petals,
    ))
}

/// Build `e` Sampler / Slice Radial (`<= 8` petals):
/// `[r] Region ▸`, `[s] Slices ▸`, `[b] Buffer Ops ▸`, `[z] Zero-Snap`, `[a] Audition`.
pub fn build_slice_radial(
    project: &Project,
    node: NodeId,
    slice_index: Option<usize>,
    total_frames: usize,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let NodeBody::Sampler(_) = &project.graph.node(node)?.body else {
        return None;
    };
    let title = match slice_index {
        Some(idx) => format!("Sampler · S{}", idx + 1),
        None => "Sampler".into(),
    };
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: "Region ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SamplerRegion {
                node,
                slice_index,
                total_frames,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Slices ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SamplerSlices {
                node,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "Buffer Ops ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SamplerBufferOps {
                node,
                total_frames,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::Z),
            label: "Zero-Snap".into(),
            role: PetalRole::Action(RadialEffect::ToggleSamplerZeroSnap),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::A),
            label: "Audition".into(),
            role: PetalRole::Action(RadialEffect::AuditionSpecificNode(node)),
        },
    ];
    Some(RadialSession::new(
        RadialKind::Sculpt(SculptSubject::SamplerSlice { node, slice_index }),
        title,
        anchor,
        petals,
    ))
}

/// Build `[r] Region ▸` sub-ring for `WaveformSlice` (`Start`, `End`, `Loop Mode`, `Loop XFade`, `Root MIDI`).
pub fn build_sampler_region_subring(
    node: NodeId,
    slice_index: Option<usize>,
    total_frames: usize,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let horizon = (total_frames.max(1_000)) as f32;
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Start".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Slice {
                    node,
                    slice_index,
                    field: SliceSculptField::Start,
                },
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: horizon,
                    step: 64.0,
                    unit: "fr",
                },
                default_norm: 0.0,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::N),
            label: "End".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Slice {
                    node,
                    slice_index,
                    field: SliceSculptField::End,
                },
                scale: ValueScale::Linear {
                    min: 1.0,
                    max: horizon,
                    step: 64.0,
                    unit: "fr",
                },
                default_norm: 1.0,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: "Loop Mode".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Slice {
                    node,
                    slice_index,
                    field: SliceSculptField::LoopMode,
                },
                scale: ValueScale::Choice(LOOP_MODE_LABELS),
                default_norm: 0.0,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::F),
            label: "Loop XFade".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Slice {
                    node,
                    slice_index,
                    field: SliceSculptField::LoopXfade,
                },
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: 100.0,
                    step: 1.0,
                    unit: "ms",
                },
                default_norm: 0.04,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: "Root MIDI".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Slice {
                    node,
                    slice_index,
                    field: SliceSculptField::RootMidi,
                },
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: 127.0,
                    step: 1.0,
                    unit: "",
                },
                default_norm: 60.0 / 127.0,
                modulatable: false,
            },
        },
    ];
    RadialSession::new(RadialKind::SubRing, "Region", anchor, petals)
}

/// Build `[s] Slices ▸` sub-ring (`Transient Slice`, `Grid 8`, `Browse Sample`).
pub fn build_sampler_slices_subring(
    node: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::T),
            label: "Transient Slice".into(),
            role: PetalRole::Action(RadialEffect::SampleProcessOp {
                node,
                op: SampleBufferOp::SliceTransients {
                    sensitivity: WAVEFORM_TRANSIENT_SENSITIVITY,
                    min_gap_ms: WAVEFORM_TRANSIENT_MIN_GAP_MS,
                    max_slices: WAVEFORM_TRANSIENT_MAX_SLICES,
                },
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::G),
            label: "Grid 8".into(),
            role: PetalRole::Action(RadialEffect::SampleProcessOp {
                node,
                op: SampleBufferOp::SliceGrid {
                    divisions: WAVEFORM_GRID_SLICE_DIVISIONS,
                    snap_zero: true,
                },
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "Browse Sample".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::SampleBrowser {
                target_sampler: Some(node),
            })),
        },
    ];
    RadialSession::new(RadialKind::SubRing, "Slices", anchor, petals)
}

/// Build `[b] Buffer Ops ▸` sub-ring (`Reverse`, `Normalize`, `Trim`).
pub fn build_sampler_buffer_ops_subring(
    project: &Project,
    node: NodeId,
    total_frames: usize,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let (start_frame, end_frame) = match project.graph.node(node).map(|n| &n.body) {
        Some(NodeBody::Sampler(sm)) => {
            let end = if sm.sample_end > 0 {
                sm.sample_end
            } else {
                total_frames.max(1)
            };
            (sm.sample_start, end.max(sm.sample_start + 1))
        }
        _ => (0, total_frames.max(1)),
    };
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: "Reverse".into(),
            role: PetalRole::Action(RadialEffect::SampleProcessOp {
                node,
                op: SampleBufferOp::Reverse,
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::N),
            label: "Normalize".into(),
            role: PetalRole::Action(RadialEffect::SampleProcessOp {
                node,
                op: SampleBufferOp::Normalize {
                    target_dbfs: DEFAULT_NORMALIZE_TARGET_DBFS,
                },
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::T),
            label: "Trim Region".into(),
            role: PetalRole::Action(RadialEffect::SampleProcessOp {
                node,
                op: SampleBufferOp::Trim {
                    start_frame,
                    end_frame,
                },
            }),
        },
    ];
    RadialSession::new(RadialKind::SubRing, "Buffer Ops", anchor, petals)
}

pub(crate) fn read_note_sculpt_norm(
    project: &Project,
    node: NodeId,
    step: u16,
    pitch: PitchSpec,
    field: NoteSculptField,
    scale: ValueScale,
) -> f32 {
    let Some(NodeBody::Notes(notes)) = project.graph.node(node).map(|n| &n.body) else {
        return 0.0;
    };
    let Some(span) = notes
        .events
        .iter()
        .find(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
        .or_else(|| notes.events.iter().find(|ev| ev.step_index() == step))
    else {
        return 0.0;
    };
    let primary = span.primary_pitch();
    let native = match field {
        NoteSculptField::Velocity => span.velocity,
        NoteSculptField::Gate => span.gate_steps(),
        NoteSculptField::Probability => span.probability,
        NoteSculptField::Ratchet => f32::from(span.ratchet),
        NoteSculptField::Octave => match primary {
            PitchSpec::Degree { octave, .. } => f32::from(octave),
            PitchSpec::Midi(m) => f32::from((m as i16 / 12) - 5),
            PitchSpec::Trigger => 0.0,
        },
        NoteSculptField::Micro => f32::from(span.micro_percent()),
        NoteSculptField::Slide => f32::from(u8::from(span.slide)),
        NoteSculptField::ChordVoicing => match primary {
            PitchSpec::Degree { chord, .. } => ChordVoicing::ALL
                .iter()
                .position(|&c| c == chord)
                .unwrap_or(0) as f32,
            PitchSpec::Midi(_) => {
                let midi_tones: Vec<u8> = span
                    .notes
                    .iter()
                    .filter_map(|p| match *p {
                        PitchSpec::Midi(m) => Some(m),
                        _ => None,
                    })
                    .collect();
                let inferred = match midi_tones.len() {
                    0 | 1 => ChordVoicing::Single,
                    2 => ChordVoicing::Fifth,
                    3 => {
                        let inv = analyze_chord(&midi_tones).is_some_and(|c| c.bass_pc.is_some());
                        if inv {
                            ChordVoicing::TriadInv1
                        } else {
                            ChordVoicing::Triad
                        }
                    }
                    4 => ChordVoicing::Seventh,
                    _ => ChordVoicing::Ninth,
                };
                ChordVoicing::ALL
                    .iter()
                    .position(|&c| c == inferred)
                    .unwrap_or(0) as f32
            }
            PitchSpec::Trigger => 0.0,
        },
        NoteSculptField::PitchMode => match primary {
            PitchSpec::Trigger => 0.0,
            PitchSpec::Midi(_) => 1.0,
            PitchSpec::Degree { .. } => 2.0,
        },
        NoteSculptField::Degree => match primary {
            PitchSpec::Degree { degree, .. } => f32::from(degree),
            _ => 1.0,
        },
    };
    scale.normalize(native)
}

pub(crate) fn read_curve_point_sculpt_norm(
    project: &Project,
    node: NodeId,
    index: usize,
    field: CurvePointSculptField,
    scale: ValueScale,
) -> f32 {
    let Some(NodeBody::Curve(curve)) = project.graph.node(node).map(|n| &n.body) else {
        return 0.0;
    };
    let Some(pt) = curve.points.get(index) else {
        return 0.0;
    };
    let native = match field {
        CurvePointSculptField::Value => pt.value,
        CurvePointSculptField::StepPos => pt.step_pos,
        CurvePointSculptField::Shape => match pt.shape {
            SegmentShape::Hold => 0.0,
            SegmentShape::Linear => 1.0,
            SegmentShape::Smooth => 2.0,
            SegmentShape::Exp(_) => 3.0,
        },
    };
    scale.normalize(native)
}

pub(crate) fn read_slice_sculpt_norm(
    project: &Project,
    node: NodeId,
    slice_index: Option<usize>,
    field: SliceSculptField,
    scale: ValueScale,
) -> f32 {
    let Some(NodeBody::Sampler(sm)) = project.graph.node(node).map(|n| &n.body) else {
        return 0.0;
    };
    let native = match field {
        SliceSculptField::Start => slice_index
            .and_then(|i| sm.slices.get(i))
            .map_or(sm.sample_start, |sl| sl.frame) as f32,
        SliceSculptField::End => sm.sample_end as f32,
        SliceSculptField::RootMidi => f32::from(sm.root_midi),
        SliceSculptField::LoopXfade => sm.loop_xfade_ms,
        SliceSculptField::LoopMode => sm.loop_mode.to_index() as f32,
    };
    scale.normalize(native)
}
