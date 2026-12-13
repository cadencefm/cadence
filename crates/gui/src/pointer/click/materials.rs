use super::*;

impl Click<'_> {
    pub(super) fn arrange(
        self,
        h: ArrangeHit,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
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
                    record_outcome(
                        app.pointer_score(ScoreOp::SeekArrangeStep { step }),
                        outcome,
                        redraw,
                    );
                }
            }
            ArrangeHit::LaneMute { lane_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::ToggleLaneMute { lane_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::LaneSolo { lane_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::ToggleLaneSolo { lane_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::AddLaneButton => {
                record_outcome(app.pointer_score(ScoreOp::QuickAddLane), outcome, redraw);
            }
            ArrangeHit::FormToggle(tile) => {
                record_outcome(app.view(WorkspaceOp::ToggleTileForm(tile)), outcome, redraw);
            }
            ArrangeHit::AddSectionButton => {
                record_outcome(app.pointer_score(ScoreOp::QuickAddSection), outcome, redraw);
            }
            ArrangeHit::CompareToggle => {
                record_outcome(
                    app.pointer_score(ScoreOp::ToggleScoreCompare),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineTab(focus) => {
                record_outcome(
                    app.pointer_score(ScoreOp::SetScoreInlineFocus(focus)),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementPhase { placement_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::CyclePlacementPhase { placement_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementOwn { placement_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::TogglePlacementOwn { placement_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementReplace { placement_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::OpenPlacementReplacePicker { placement_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementLocal { placement_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::OpenPlacementLocalSteps { placement_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementOpenRack {
                lane_id,
                placement_id,
                start_step,
            } => {
                record_outcome(
                    app.pointer_score(ScoreOp::OpenArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionLoop { section_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::LoopSection { section_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionDup { section_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::AppendSectionPass { section_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionEdit { section_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::EditSection { section_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineOpenOrbit { instance_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::OpenOrbitLens { instance_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineLaneReplaceRack { lane_id } => {
                record_outcome(
                    app.pointer_score(ScoreOp::OpenLaneReplaceRack { lane_id }),
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineLaneTranspose { lane_id, delta } => {
                record_outcome(
                    app.pointer_score(ScoreOp::NudgeLaneTranspose { lane_id, delta }),
                    outcome,
                    redraw,
                );
            }
            _ => {}
        }
    }
    pub(super) fn pattern(
        self,
        h: PatternHit,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        let Self {
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        match h {
            PatternHit::NoteBar { step, voice, .. } => {
                record_outcome(
                    app.pointer_material(MaterialOp::SelectPatternNote { step, voice }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::PianoRollBody => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        record_outcome(
                            app.pointer_material(MaterialOp::ClickPatternNoteCell {
                                step,
                                midi,
                                voice: None,
                            }),
                            outcome,
                            redraw,
                        );
                    } else {
                        record_outcome(
                            app.pointer_material(MaterialOp::SelectPatternStep { step }),
                            outcome,
                            redraw,
                        );
                    }
                }
            }
            PatternHit::RhythmPad { step } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ToggleRhythmStep { step }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::SourceChip { node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::OpenSourceNode { node_id }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::MaterialTab { tile, tab } => {
                record_outcome(
                    app.pointer_material(MaterialOp::SetMaterialRackTab { tile, tab }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageChip { tile, node_id }
            | PatternHit::SideInput { tile, node_id }
            | PatternHit::MonitorHeader { tile, node_id }
            | PatternHit::PatchbayNode { tile, node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: None,
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageBypass { node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ToggleTransformBypass { node_id }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageMonitorPin { tile, node_id }
            | PatternHit::MonitorUnpin { tile, node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ToggleMaterialStageMonitorPin {
                        tile,
                        node_id,
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::AddStage { tile, anchor_node } => {
                record_outcome(
                    app.pointer_material(MaterialOp::OpenMaterialAddStagePicker {
                        tile,
                        anchor_node,
                    }),
                    outcome,
                    redraw,
                );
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
                record_outcome(
                    app.pointer_material(MaterialOp::OpenMaterialSideInputPicker {
                        tile,
                        target_node,
                        side_index,
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::EditScope { tile, scope } => {
                record_outcome(
                    app.pointer_material(MaterialOp::SetMaterialEditScope { tile, scope }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::ForkCopy { tile, node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ForkMaterialNode { tile, node_id }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::ClearScopeOverride {
                tile,
                authored_node,
            } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ClearMaterialScopeOverride {
                        tile,
                        authored_node,
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::UsesBadge { node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::OpenMaterialUsesPicker { node_id }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TraceToggle { tile } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ToggleMaterialTrace { tile }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TraceStep {
                tile,
                node_id,
                step,
            } => {
                record_outcome(
                    app.pointer_material(MaterialOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: Some(step),
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::NewMaterialButton { tile } => {
                record_outcome(app.view(WorkspaceOp::FocusTile(tile)), outcome, redraw);
                record_outcome(
                    app.pointer_overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::NewMaterial { tile: Some(tile) },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::BranchButton { tile, node_id } => {
                record_outcome(app.view(WorkspaceOp::FocusTile(tile)), outcome, redraw);
                record_outcome(
                    app.pointer_overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::BranchPattern {
                            tile: Some(tile),
                            node_id,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformBypass { node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::ToggleTransformBypass { node_id }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformModeCycle { node_id } => {
                record_outcome(
                    app.pointer_material(MaterialOp::CycleTransformMode { node_id }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformDial { .. } => {}
            PatternHit::ComposeToggle => {
                record_outcome(
                    app.pointer_material(MaterialOp::TogglePhraseBloom { tile: None }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::GhostsToggle => {
                record_outcome(
                    app.pointer_material(MaterialOp::TogglePatternGhosts),
                    outcome,
                    redraw,
                );
            }
            PatternHit::ComposePetal(index) => {
                record_outcome(
                    app.pointer_material(MaterialOp::ActivatePatternComposePetal { index }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TupletOption(divisor) => {
                record_outcome(
                    app.pointer_material(MaterialOp::SelectPatternTupletOption { divisor }),
                    outcome,
                    redraw,
                );
            }
            PatternHit::TupletBackdrop => {}
            _ => {}
        }
    }
}
