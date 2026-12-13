use super::{Click, ClickStep};
use crate::hit::{ArrangeHit, PatternHit};
use crate::pointer::geometry::{
    arrange_step_at_x, find_arrange_view_for_tile, find_pattern_view_for_tile, pattern_midi_at_y,
    pattern_slot_zoom_scroll, pattern_step_at_x,
};
use cadence_app::pointer::{MaterialOp, OverlayOp, ScoreOp, WorkspaceOp};
use cadence_app::RadialTarget;

impl Click<'_> {
    pub(super) fn arrange(self, h: ArrangeHit, emit: &mut impl FnMut(ClickStep)) {
        let Self {
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        match h {
            ArrangeHit::Ruler | ArrangeHit::TimelineBody => {
                if let Some(arrange) = find_arrange_view_for_tile(frame, tile) {
                    let step = arrange_step_at_x(bounds, pos[0], arrange);
                    emit(ClickStep::Score(ScoreOp::SeekArrangeStep { step }));
                }
            }
            ArrangeHit::LaneMute { lane_id } => {
                emit(ClickStep::Score(ScoreOp::ToggleLaneMute { lane_id }));
            }
            ArrangeHit::LaneSolo { lane_id } => {
                emit(ClickStep::Score(ScoreOp::ToggleLaneSolo { lane_id }));
            }
            ArrangeHit::AddLaneButton => {
                emit(ClickStep::Score(ScoreOp::QuickAddLane));
            }
            ArrangeHit::FormToggle(tile) => {
                emit(ClickStep::View(WorkspaceOp::ToggleTileForm(tile)));
            }
            ArrangeHit::AddSectionButton => {
                emit(ClickStep::Score(ScoreOp::QuickAddSection));
            }
            ArrangeHit::CompareToggle => {
                emit(ClickStep::Score(ScoreOp::ToggleScoreCompare));
            }
            ArrangeHit::InlineTab(focus) => {
                emit(ClickStep::Score(ScoreOp::SetScoreInlineFocus(focus)));
            }
            ArrangeHit::InlinePlacementPhase { placement_id } => {
                emit(ClickStep::Score(ScoreOp::CyclePlacementPhase {
                    placement_id,
                }));
            }
            ArrangeHit::InlinePlacementOwn { placement_id } => {
                emit(ClickStep::Score(ScoreOp::TogglePlacementOwn {
                    placement_id,
                }));
            }
            ArrangeHit::InlinePlacementReplace { placement_id } => {
                emit(ClickStep::Score(ScoreOp::OpenPlacementReplacePicker {
                    placement_id,
                }));
            }
            ArrangeHit::InlinePlacementLocal { placement_id } => {
                emit(ClickStep::Score(ScoreOp::OpenPlacementLocalSteps {
                    placement_id,
                }));
            }
            ArrangeHit::InlinePlacementOpenRack {
                lane_id,
                placement_id,
                start_step,
            } => {
                emit(ClickStep::Score(ScoreOp::OpenArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                }));
            }
            ArrangeHit::InlineSectionLoop { section_id } => {
                emit(ClickStep::Score(ScoreOp::LoopSection { section_id }));
            }
            ArrangeHit::InlineSectionDup { section_id } => {
                emit(ClickStep::Score(ScoreOp::AppendSectionPass { section_id }));
            }
            ArrangeHit::InlineSectionEdit { section_id } => {
                emit(ClickStep::Score(ScoreOp::EditSection { section_id }));
            }
            ArrangeHit::InlineOpenOrbit { instance_id } => {
                emit(ClickStep::Score(ScoreOp::OpenOrbitLens { instance_id }));
            }
            ArrangeHit::InlineLaneReplaceRack { lane_id } => {
                emit(ClickStep::Score(ScoreOp::OpenLaneReplaceRack { lane_id }));
            }
            ArrangeHit::InlineLaneTranspose { lane_id, delta } => {
                emit(ClickStep::Score(ScoreOp::NudgeLaneTranspose {
                    lane_id,
                    delta,
                }));
            }
            _ => {}
        }
    }

    pub(super) fn pattern(self, h: PatternHit, emit: &mut impl FnMut(ClickStep)) {
        let Self {
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        match h {
            PatternHit::NoteBar { step, voice, .. } => {
                emit(ClickStep::Material(MaterialOp::SelectPatternNote {
                    step,
                    voice,
                }));
            }
            PatternHit::PianoRollBody => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        emit(ClickStep::Material(MaterialOp::ClickPatternNoteCell {
                            step,
                            midi,
                            voice: None,
                        }));
                    } else {
                        emit(ClickStep::Material(MaterialOp::SelectPatternStep { step }));
                    }
                }
            }
            PatternHit::RhythmPad { step } => {
                emit(ClickStep::Material(MaterialOp::ToggleRhythmStep { step }));
            }
            PatternHit::SourceChip { node_id } => {
                emit(ClickStep::Material(MaterialOp::OpenSourceNode { node_id }));
            }
            PatternHit::MaterialTab { tile, tab } => {
                emit(ClickStep::Material(MaterialOp::SetMaterialRackTab {
                    tile,
                    tab,
                }));
            }
            PatternHit::StageChip { tile, node_id }
            | PatternHit::SideInput { tile, node_id }
            | PatternHit::MonitorHeader { tile, node_id }
            | PatternHit::PatchbayNode { tile, node_id } => {
                emit(ClickStep::Material(MaterialOp::SelectMaterialStage {
                    tile,
                    node_id,
                    step: None,
                }));
            }
            PatternHit::StageBypass { node_id } => {
                emit(ClickStep::Material(MaterialOp::ToggleTransformBypass {
                    node_id,
                }));
            }
            PatternHit::StageMonitorPin { tile, node_id }
            | PatternHit::MonitorUnpin { tile, node_id } => {
                emit(ClickStep::Material(
                    MaterialOp::ToggleMaterialStageMonitorPin { tile, node_id },
                ));
            }
            PatternHit::AddStage { tile, anchor_node } => {
                emit(ClickStep::Material(
                    MaterialOp::OpenMaterialAddStagePicker { tile, anchor_node },
                ));
            }
            PatternHit::SideInputSwap {
                tile,
                target_node,
                side_index,
            }
            | PatternHit::PatchbaySidePort {
                tile,
                target_node,
                side_index,
            } => {
                emit(ClickStep::Material(
                    MaterialOp::OpenMaterialSideInputPicker {
                        tile,
                        target_node,
                        side_index,
                    },
                ));
            }
            PatternHit::EditScope { tile, scope } => {
                emit(ClickStep::Material(MaterialOp::SetMaterialEditScope {
                    tile,
                    scope,
                }));
            }
            PatternHit::ForkCopy { tile, node_id } => {
                emit(ClickStep::Material(MaterialOp::ForkMaterialNode {
                    tile,
                    node_id,
                }));
            }
            PatternHit::ClearScopeOverride {
                tile,
                authored_node,
            } => {
                emit(ClickStep::Material(
                    MaterialOp::ClearMaterialScopeOverride {
                        tile,
                        authored_node,
                    },
                ));
            }
            PatternHit::UsesBadge { node_id } => {
                emit(ClickStep::Material(MaterialOp::OpenMaterialUsesPicker {
                    node_id,
                }));
            }
            PatternHit::TraceToggle { tile } => {
                emit(ClickStep::Material(MaterialOp::ToggleMaterialTrace {
                    tile,
                }));
            }
            PatternHit::TraceStep {
                tile,
                node_id,
                step,
            } => {
                emit(ClickStep::Material(MaterialOp::SelectMaterialStage {
                    tile,
                    node_id,
                    step: Some(step),
                }));
            }
            PatternHit::NewMaterialButton { tile } => {
                emit(ClickStep::View(WorkspaceOp::FocusTile(tile)));
                emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                    target: RadialTarget::NewMaterial { tile: Some(tile) },
                    anchor_x: pos[0],
                    anchor_y: pos[1],
                }));
            }
            PatternHit::BranchButton { tile, node_id } => {
                emit(ClickStep::View(WorkspaceOp::FocusTile(tile)));
                emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                    target: RadialTarget::BranchPattern {
                        tile: Some(tile),
                        node_id,
                    },
                    anchor_x: pos[0],
                    anchor_y: pos[1],
                }));
            }
            PatternHit::TransformBypass { node_id } => {
                emit(ClickStep::Material(MaterialOp::ToggleTransformBypass {
                    node_id,
                }));
            }
            PatternHit::TransformModeCycle { node_id } => {
                emit(ClickStep::Material(MaterialOp::CycleTransformMode {
                    node_id,
                }));
            }
            PatternHit::TransformDial { .. } => {}
            PatternHit::ComposeToggle => {
                emit(ClickStep::Material(MaterialOp::TogglePhraseBloom {
                    tile: None,
                }));
            }
            PatternHit::GhostsToggle => {
                emit(ClickStep::Material(MaterialOp::TogglePatternGhosts));
            }
            PatternHit::ComposePetal(index) => {
                emit(ClickStep::Material(
                    MaterialOp::ActivatePatternComposePetal { index },
                ));
            }
            PatternHit::TupletOption(divisor) => {
                emit(ClickStep::Material(MaterialOp::SelectPatternTupletOption {
                    divisor,
                }));
            }
            PatternHit::TupletBackdrop => {}
            _ => {}
        }
    }
}
