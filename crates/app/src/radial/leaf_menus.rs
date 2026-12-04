//! Leaf-drawer Sculpt radials (`e` on Piano Roll `NoteSpan`, `CurvePoint`, and `Sampler` Slice)
//! plus normalized value readers.

use super::{
    CurvePointSculptField, NoteSculptField, PetalRole, PetalTag, RadialEffect, RadialKind,
    RadialPetal, RadialSession, SculptSubject, SculptTarget, SheetRequest, SliceSculptField,
    SubRingKind,
};
use cadence_core::graph::{
    ChordVoicing, NodeBody, NodeId, PitchSpec, Project, SafeTag, SegmentShape, ValueScale,
};
use cadence_core::music::{DEFAULT_GATE, DEFAULT_VELOCITY, MAX_GATE_STEPS, MIN_GATE_STEPS};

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

/// Build `e` Note Radial inside `PianoRollCanvas`.
pub fn build_note_sculpt_radial(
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
            SafeTag::S,
            "Slide",
            NoteSculptField::Slide,
            ValueScale::Bool,
            0.0,
        ),
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::C),
            label: "Pitch & Chords >".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::NotePitchChords {
                node,
                step,
                pitch,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::A),
            label: "Param Locks".into(),
            role: PetalRole::Action(RadialEffect::OpenNoteLocks { node, step, pitch }),
        },
    ];
    RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Note { node, step, pitch }),
        format!("Note · Step {}", step + 1),
        anchor,
        petals,
    )
}

/// Build composable `Pitch & Chords >` sub-ring for `NoteSpan` sculpting (4 petals).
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
    RadialSession::new(
        RadialKind::SubRing,
        format!("Pitch & Chords · Step {}", step + 1),
        anchor,
        petals,
    )
}

/// Build `e` Breakpoint Radial inside `CurveCanvas`.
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

/// Build `e` Region / Slice Radial inside `WaveformCanvas`.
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
            tag: PetalTag::Safe(SafeTag::B),
            label: "Browse Sample".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::SampleBrowser {
                target_sampler: Some(node),
            })),
        },
    ];
    Some(RadialSession::new(
        RadialKind::Sculpt(SculptSubject::SamplerSlice { node, slice_index }),
        "Sampler Region / Slice",
        anchor,
        petals,
    ))
}

pub(super) fn read_note_sculpt_norm(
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
            _ => 0.0,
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

pub(super) fn read_curve_point_sculpt_norm(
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

pub(super) fn read_slice_sculpt_norm(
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
            .map_or(sm.sample_start as f32, |s| s.frame as f32),
        SliceSculptField::End => sm.sample_end as f32,
        SliceSculptField::RootMidi => f32::from(sm.root_midi),
        SliceSculptField::LoopXfade => sm.loop_xfade_ms,
        SliceSculptField::LoopMode => sm.loop_mode.to_index() as f32,
    };
    scale.normalize(native)
}
