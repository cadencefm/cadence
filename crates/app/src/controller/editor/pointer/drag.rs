use super::*;
use crate::controller::dispatch::SelectionEdit;

/// Drag commands dispatched through [`App::pointer_drag`].
#[derive(Clone, Debug, PartialEq)]
pub enum DragOp {
    MoveArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    ResizeArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_length_steps: u32,
    },
    MoveArrangePlacementsGroup {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
    },
    MovePatternMultiNotes {
        delta_step: isize,
        delta_midi: i16,
    },
    PaintPatternNote {
        step: usize,
        midi: u8,
        gate: f32,
    },
    MovePatternNote {
        from: PatternNoteSource,
        to_step: usize,
        to_midi: u8,
    },
    SetPatternNoteGate {
        step: usize,
        voice: usize,
        gate: f32,
    },
    SetPatternNoteVelocity {
        step: usize,
        voice: usize,
        velocity: f32,
    },
    SetValuePoint {
        index: usize,
        value: f32,
    },
    NudgeControlRow {
        row: usize,
        delta: i8,
    },
    SetParamNormalized {
        address: ParamRef,
        norm: f32,
    },
    SetParamPairNormalized {
        a: (ParamRef, f32),
        b: (ParamRef, f32),
    },
    SetRackFader {
        rack: RackRef,
        norm: f32,
    },
    SetRackPan {
        rack: RackRef,
        norm: f32,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    ScrubRadialPetal {
        stamp: OverlayStamp,
        index: usize,
        norm: f32,
    },
    SetPlacementOffset {
        placement_id: Id,
        offset_steps: i32,
    },
}

/// Continuous pointer drags can only edit authored parameters/notes/spans,
/// scrub a radial petal, or move a macro/control row.
pub(in crate::controller) enum DragOutcome {
    Done,
    Control(usize, super::super::RowAction),
    MacroPosition { index: u8, value: f32 },
    Scrub { index: usize, norm: f32 },
    Select(SelectionEdit),
    Author(SongOp),
}

impl DragOp {
    pub(in crate::controller) fn resolve(
        self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        drag: PointerDragSession,
        stamp: Option<OverlayStamp>,
    ) -> Result<DragOutcome> {
        let project = document.project();
        Ok(match self {
            Self::MoveArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => {
                let block = workspace
                    .arrange()
                    .block(project, placement_id)
                    .context("Placement missing")?;
                DragOutcome::Author(
                    ScoreGesture::Span {
                        placement: placement_id,
                        lane: Some(lane_id),
                        start: new_start_step.into(),
                        length: block.length_steps().into(),
                        edge: SpanEdge::Move,
                    }
                    .into(),
                )
            }
            Self::ResizeArrangePlacement {
                lane_id,
                placement_id,
                new_length_steps,
            } => {
                let block = workspace
                    .arrange()
                    .block(project, placement_id)
                    .context("Placement missing")?;
                let length = block
                    .as_play()
                    .into_iter()
                    .flat_map(|p| &p.exceptions)
                    .map(|exception| exception.step.saturating_add(1))
                    .fold(new_length_steps, u32::max);
                DragOutcome::Author(
                    ScoreGesture::Span {
                        placement: placement_id,
                        lane: Some(lane_id),
                        start: block.start_step().into(),
                        length: length
                            .max(crate::controller::dispatch::MIN_PLACEMENT_STEPS)
                            .into(),
                        edge: SpanEdge::Resize,
                    }
                    .into(),
                )
            }
            Self::MoveArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => DragOutcome::Select(SelectionEdit::Placements {
                items,
                delta_lane,
                delta_steps,
                operation: GroupOperation::Move,
            }),
            Self::MovePatternMultiNotes {
                delta_step,
                delta_midi,
            } => DragOutcome::Select(SelectionEdit::Notes {
                delta_step,
                delta_midi,
                operation: GroupOperation::Move,
            }),
            Self::PaintPatternNote { step, midi, gate } => {
                DragOutcome::Select(SelectionEdit::PaintNote {
                    step,
                    midi,
                    gate: Some(gate),
                })
            }
            Self::MovePatternNote {
                from,
                to_step,
                to_midi,
            } => DragOutcome::Select(SelectionEdit::MoveNote {
                operation: GroupOperation::Move,
                from,
                to_step,
                to_midi,
            }),
            Self::SetPatternNoteGate { step, voice, gate } => {
                DragOutcome::Select(SelectionEdit::Voice {
                    step,
                    voice,
                    change: editing::VoiceAdjustment::Gate(gate),
                })
            }
            Self::SetPatternNoteVelocity {
                step,
                voice,
                velocity,
            } => DragOutcome::Select(SelectionEdit::Voice {
                step,
                voice,
                change: editing::VoiceAdjustment::Velocity(velocity),
            }),
            Self::SetValuePoint { index, value } => {
                DragOutcome::Select(SelectionEdit::ValuePoint { index, value })
            }
            Self::NudgeControlRow { row, delta } => {
                DragOutcome::Control(row, super::super::RowAction::Drag(delta))
            }
            Self::SetParamNormalized { address, norm } => {
                DragOutcome::Author(HandGesture::Position(address, norm).into())
            }
            Self::SetParamPairNormalized { a, b } => {
                DragOutcome::Author(HandGesture::Pair(a, b).into())
            }
            Self::SetRackFader { rack, norm } | Self::SetRackPan { rack, norm } => {
                let param = if matches!(self, Self::SetRackFader { .. }) {
                    OutParam::Gain
                } else {
                    OutParam::Pan
                };
                if !workspace.select_mixer_strip(project, rack) {
                    return Ok(DragOutcome::Done);
                }
                workspace.follow_selection(project);
                DragOutcome::Author(
                    HandGesture::Position(ParamRef::Out { rack, param }, norm).into(),
                )
            }
            Self::SetMacroValue { index, value } => DragOutcome::MacroPosition { index, value },
            Self::ScrubRadialPetal {
                stamp: source,
                index,
                norm,
            } => {
                if stamp.is_some_and(|current| source.accepts_scrub(&current, drag)) {
                    DragOutcome::Scrub { index, norm }
                } else {
                    DragOutcome::Done
                }
            }
            Self::SetPlacementOffset {
                placement_id,
                offset_steps,
            } => DragOutcome::Author(
                ScoreGesture::Offset {
                    placement: placement_id,
                    steps: offset_steps,
                }
                .into(),
            ),
        })
    }
}
