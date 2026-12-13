use super::*;
use crate::controller::dispatch::SelectionEdit;

/// Drag commands dispatched through [`App::apply`].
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

impl DragOp {
    pub(in crate::controller::editor) fn resolve(
        self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        drag: PointerDragSession,
        stamp: Option<OverlayStamp>,
    ) -> Result<Reply> {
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
                Reply::command(ScoreGesture::Span {
                    placement: placement_id,
                    lane: Some(lane_id),
                    start: new_start_step.into(),
                    length: block.length_steps().into(),
                    edge: SpanEdge::Move,
                })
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
                Reply::command(ScoreGesture::Span {
                    placement: placement_id,
                    lane: Some(lane_id),
                    start: block.start_step().into(),
                    length: length
                        .max(crate::controller::dispatch::MIN_PLACEMENT_STEPS)
                        .into(),
                    edge: SpanEdge::Resize,
                })
            }
            Self::MoveArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => Reply::Select(SelectionEdit::Placements {
                items,
                delta_lane,
                delta_steps,
                operation: GroupOperation::Move,
            }),
            Self::MovePatternMultiNotes {
                delta_step,
                delta_midi,
            } => Reply::Select(SelectionEdit::Notes {
                delta_step,
                delta_midi,
                operation: GroupOperation::Move,
            }),
            Self::PaintPatternNote { step, midi, gate } => {
                Reply::Select(SelectionEdit::PaintNote {
                    step,
                    midi,
                    gate: Some(gate),
                })
            }
            Self::MovePatternNote {
                from,
                to_step,
                to_midi,
            } => Reply::Select(SelectionEdit::MoveNote {
                operation: GroupOperation::Move,
                from,
                to_step,
                to_midi,
            }),
            Self::SetPatternNoteGate { step, voice, gate } => Reply::Select(SelectionEdit::Voice {
                step,
                voice,
                change: editing::VoiceAdjustment::Gate(gate),
            }),
            Self::SetPatternNoteVelocity {
                step,
                voice,
                velocity,
            } => Reply::Select(SelectionEdit::Voice {
                step,
                voice,
                change: editing::VoiceAdjustment::Velocity(velocity),
            }),
            Self::SetValuePoint { index, value } => {
                Reply::Select(SelectionEdit::ValuePoint { index, value })
            }
            Self::NudgeControlRow { row, delta } => {
                Reply::Control(row, super::super::RowAction::Drag(delta))
            }
            Self::SetParamNormalized { address, norm } => {
                Reply::command(HandGesture::Position(address, norm))
            }
            Self::SetParamPairNormalized { a, b } => Reply::command(HandGesture::Pair(a, b)),
            Self::SetRackFader { rack, norm } | Self::SetRackPan { rack, norm } => {
                let param = if matches!(self, Self::SetRackFader { .. }) {
                    OutParam::Gain
                } else {
                    OutParam::Pan
                };
                if !workspace.select_mixer_strip(project, rack) {
                    return Ok(Reply::Done);
                }
                workspace.follow_selection(project);
                Reply::command(HandGesture::Position(ParamRef::Out { rack, param }, norm))
            }
            Self::SetMacroValue { index, value } => Reply::MacroPosition { index, value },
            Self::ScrubRadialPetal {
                stamp: source,
                index,
                norm,
            } => {
                if stamp.is_some_and(|current| source.accepts_scrub(&current, drag)) {
                    Reply::Scrub { index, norm }
                } else {
                    Reply::Done
                }
            }
            Self::SetPlacementOffset {
                placement_id,
                offset_steps,
            } => Reply::command(ScoreGesture::Offset {
                placement: placement_id,
                steps: offset_steps,
            }),
        })
    }
}
