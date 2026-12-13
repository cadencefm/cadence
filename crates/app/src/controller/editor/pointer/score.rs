use super::*;
use crate::controller::dispatch::SelectionEdit;

/// Score commands dispatched through [`App::pointer_score`].
#[derive(Clone, Debug, PartialEq)]
pub enum ScoreOp {
    SeekArrangeStep {
        step: u32,
    },
    SelectArrangeSection {
        instance_id: Id,
    },
    OpenArrangeSection {
        instance_id: Id,
    },
    SelectFormSection {
        section_id: Id,
    },
    QuickAddSection,
    ToggleScoreCompare,
    SetScoreInlineFocus(crate::layout::ScoreInlineFocus),
    CyclePlacementPhase {
        placement_id: Id,
    },
    TogglePlacementOwn {
        placement_id: Id,
    },
    OpenPlacementReplacePicker {
        placement_id: Id,
    },
    OpenPlacementLocalSteps {
        placement_id: Id,
    },
    OpenLaneReplaceRack {
        lane_id: Id,
    },
    LoopSection {
        section_id: Id,
    },
    AppendSectionPass {
        section_id: Id,
    },
    EditSection {
        section_id: Id,
    },
    NudgeLaneTranspose {
        lane_id: Id,
        delta: i8,
    },
    SelectArrangeLane {
        lane_id: Id,
    },
    OpenArrangeLane {
        lane_id: Id,
    },
    ToggleLaneMute {
        lane_id: Id,
    },
    ToggleLaneSolo {
        lane_id: Id,
    },
    CreateAndPlacePatternAt {
        lane_id: Id,
        step: u32,
    },
    QuickAddLane,
    SelectArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    OpenArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    DuplicateArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    MarqueeSelectArrange {
        start_row: usize,
        end_row: usize,
        start_step: u32,
        end_step: u32,
    },
    ExtendArrangeSelection {
        lane_id: Id,
        start_step: u32,
        end_step: u32,
    },
    DuplicateArrangePlacementsGroup {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
    },
    SelectOrbitPlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
        open: bool,
    },
    OpenOrbitLens {
        instance_id: Option<Id>,
    },
}

/// Typed outcome of resolving a score pointer operation.
///
/// Score gestures can navigate, edit arrangement/score state, and trigger live
/// section looping or lane mix flags, never session/file/quit/hardware actions.
pub(in crate::controller) enum ScoreOutcome {
    Done,
    Message(String),
    LeaveFollow(Option<String>),
    Seek(u32),
    Visit(crate::workspace::Visit),
    Cursor(Cursor),
    View(ViewOp),
    LoopSection(Id),
    ToggleLaneMix {
        lane_id: Id,
        flag: MixFlag,
    },
    InspectLane(Id),
    ReplaceLaneRack(Id),
    ReplacePlacement(Id),
    EditSection(Id),
    QuickAddLane,
    ScoreGesture(ScoreGesture),
    NudgeLaneTranspose {
        lane_id: Id,
        delta: i8,
        repeat: bool,
    },
    Select(SelectionEdit),
}

impl ScoreOp {
    pub(in crate::controller) fn resolve(
        self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        drag: PointerDragSession,
    ) -> Result<ScoreOutcome> {
        use crate::workspace::{PlacementVisit, ScoreRange, Visit};
        let project = document.project();
        let nudge = |target| {
            ScoreOutcome::ScoreGesture(ScoreGesture::Nudge {
                target,
                direction: 1,
                coarse: false,
                repeat: false,
            })
        };
        let section = |id, focus| ScoreOutcome::Visit(Visit::Section { id, focus });
        let select = |workspace: &mut crate::workspace::Workspace, range| {
            let message = workspace.select_score_range(project, range).map(|count| {
                format!(
                    "Selected {count} placement{}",
                    if count == 1 { "" } else { "s" }
                )
            });
            ScoreOutcome::LeaveFollow(message)
        };
        Ok(match self {
            Self::SeekArrangeStep { step } => {
                let step = step.min(project.arrangement_steps().saturating_sub(1) as u32);
                workspace.anchor_score_selection(project, None, step);
                ScoreOutcome::Seek(step)
            }
            Self::SelectArrangeSection { instance_id } => {
                if project.instance(instance_id).is_some() {
                    section(instance_id, false)
                } else {
                    ScoreOutcome::Done
                }
            }
            Self::OpenArrangeSection { instance_id } => section(instance_id, true),
            Self::SelectFormSection { section_id } => {
                let instances = project.instances_of(section_id);
                let Some(section) = project.section(section_id) else {
                    return Ok(ScoreOutcome::Done);
                };
                if instances.is_empty() {
                    return Ok(ScoreOutcome::Done);
                }
                let cursor = workspace.arrange().step;
                let position = instances.iter().position(|i| {
                    (i.start_step..i.start_step.saturating_add(section.length_steps))
                        .contains(&cursor)
                });
                let next = position.map_or(0, |i| (i + 1) % instances.len());
                ScoreOutcome::Visit(Visit::Section {
                    id: instances[next].id,
                    focus: false,
                })
            }
            Self::QuickAddSection => ScoreOutcome::ScoreGesture(ScoreGesture::AppendSection),
            Self::ToggleScoreCompare => ScoreOutcome::Message(
                if workspace.toggle_score_compare() {
                    "Score Compare ON (input vs output)"
                } else {
                    "Score Compare OFF"
                }
                .into(),
            ),
            Self::SetScoreInlineFocus(focus) => {
                workspace.set_score_inline(focus);
                ScoreOutcome::Done
            }
            Self::CyclePlacementPhase { placement_id } => {
                nudge(ScoreControl::PlacementPhase(placement_id))
            }
            Self::TogglePlacementOwn { placement_id } => {
                nudge(ScoreControl::PlacementScope(placement_id))
            }
            Self::OpenPlacementReplacePicker { placement_id } => {
                ScoreOutcome::ReplacePlacement(placement_id)
            }
            Self::OpenPlacementLocalSteps { placement_id } => {
                ScoreOutcome::View(ViewOp::OpenLocalScope {
                    placement: Some(placement_id),
                })
            }
            Self::OpenLaneReplaceRack { lane_id } => ScoreOutcome::ReplaceLaneRack(lane_id),
            Self::LoopSection { section_id } => ScoreOutcome::LoopSection(section_id),
            Self::AppendSectionPass { section_id } => {
                ScoreOutcome::ScoreGesture(ScoreGesture::AppendPass(section_id))
            }
            Self::EditSection { section_id } => ScoreOutcome::EditSection(section_id),
            Self::NudgeLaneTranspose { lane_id, delta } => ScoreOutcome::NudgeLaneTranspose {
                lane_id,
                delta,
                repeat: drag.is_active(),
            },
            Self::SelectArrangeLane { lane_id } => ScoreOutcome::Cursor(Cursor::Lane(lane_id)),
            Self::OpenArrangeLane { lane_id } => ScoreOutcome::InspectLane(lane_id),
            Self::ToggleLaneMute { lane_id } => ScoreOutcome::ToggleLaneMix {
                lane_id,
                flag: MixFlag::Mute,
            },
            Self::ToggleLaneSolo { lane_id } => ScoreOutcome::ToggleLaneMix {
                lane_id,
                flag: MixFlag::Solo,
            },
            Self::CreateAndPlacePatternAt { lane_id, step } => {
                ScoreOutcome::Select(SelectionEdit::CreatePlacement {
                    lane: lane_id,
                    step,
                })
            }
            Self::QuickAddLane => ScoreOutcome::QuickAddLane,
            Self::SelectOrbitPlacement {
                lane_id,
                placement_id,
                start_step,
                open: false,
            }
            | Self::SelectArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                if !workspace.pick_placement(project, lane_id, placement_id, start_step) {
                    return Ok(ScoreOutcome::Done);
                }
                ScoreOutcome::LeaveFollow(None)
            }
            Self::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }
            | Self::SelectOrbitPlacement {
                lane_id,
                placement_id,
                start_step,
                open: true,
            } => ScoreOutcome::Visit(Visit::Placement(PlacementVisit::Hit {
                lane: lane_id,
                placement: placement_id,
                step: start_step,
            })),
            Self::DuplicateArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => ScoreOutcome::Select(SelectionEdit::DuplicatePlacement {
                placement: placement_id,
                source: None,
                lane: Some(lane_id),
                step: Some(new_start_step),
            }),
            Self::MarqueeSelectArrange {
                start_row,
                end_row,
                start_step,
                end_step,
            } => select(
                workspace,
                ScoreRange::Box {
                    rows: (start_row, end_row),
                    steps: (start_step, end_step),
                },
            ),
            Self::ExtendArrangeSelection {
                lane_id,
                start_step,
                end_step,
            } => select(
                workspace,
                ScoreRange::Extend {
                    lane: lane_id,
                    steps: (start_step, end_step),
                },
            ),
            Self::DuplicateArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => ScoreOutcome::Select(SelectionEdit::Placements {
                items,
                delta_lane,
                delta_steps,
                operation: GroupOperation::Duplicate,
            }),
            Self::OpenOrbitLens { instance_id } => {
                match instance_id.or_else(|| workspace.active_orbit_instance_id(project)) {
                    Some(id) => section(id, true),
                    None => ScoreOutcome::View(ViewOp::Workspace(WorkspaceOp::OpenDeck(
                        DeckKind::Orbit,
                    ))),
                }
            }
        })
    }
}
