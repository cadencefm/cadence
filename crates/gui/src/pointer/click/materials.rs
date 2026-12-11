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
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
            }
            ArrangeHit::LaneMute { lane_id } => {
                apply_op(app, PointerOp::ToggleLaneMute { lane_id }, outcome, redraw);
            }
            ArrangeHit::LaneSolo { lane_id } => {
                apply_op(app, PointerOp::ToggleLaneSolo { lane_id }, outcome, redraw);
            }
            ArrangeHit::AddLaneButton => {
                apply_op(app, PointerOp::QuickAddLane, outcome, redraw);
            }
            ArrangeHit::FormToggle(tile) => {
                apply_op(app, PointerOp::ToggleTileForm(tile), outcome, redraw);
            }
            ArrangeHit::AddSectionButton => {
                apply_op(app, PointerOp::QuickAddSection, outcome, redraw);
            }
            ArrangeHit::CompareToggle => {
                apply_op(app, PointerOp::ToggleScoreCompare, outcome, redraw);
            }
            ArrangeHit::InlineTab(focus) => {
                apply_op(app, PointerOp::SetScoreInlineFocus(focus), outcome, redraw);
            }
            ArrangeHit::InlinePlacementPhase { placement_id } => {
                apply_op(
                    app,
                    PointerOp::CyclePlacementPhase { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementOwn { placement_id } => {
                apply_op(
                    app,
                    PointerOp::TogglePlacementOwn { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementReplace { placement_id } => {
                apply_op(
                    app,
                    PointerOp::OpenPlacementReplacePicker { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementLocal { placement_id } => {
                apply_op(
                    app,
                    PointerOp::OpenPlacementLocalSteps { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementOpenRack {
                lane_id,
                placement_id,
                start_step,
            } => {
                apply_op(
                    app,
                    PointerOp::OpenArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionLoop { section_id } => {
                apply_op(app, PointerOp::LoopSection { section_id }, outcome, redraw);
            }
            ArrangeHit::InlineSectionDup { section_id } => {
                apply_op(
                    app,
                    PointerOp::DuplicateSection { section_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionEdit { section_id } => {
                apply_op(app, PointerOp::EditSection { section_id }, outcome, redraw);
            }
            ArrangeHit::InlineOpenOrbit { instance_id } => {
                apply_op(
                    app,
                    PointerOp::OpenOrbitLens { instance_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineLaneOpenRack { lane_id } => {
                apply_op(app, PointerOp::OpenLaneRack { lane_id }, outcome, redraw);
            }
            ArrangeHit::InlineLaneReplaceRack { lane_id } => {
                apply_op(
                    app,
                    PointerOp::OpenLaneReplaceRack { lane_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineLaneTranspose { lane_id, delta } => {
                apply_op(
                    app,
                    PointerOp::NudgeLaneTranspose { lane_id, delta },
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
                apply_op(
                    app,
                    PointerOp::SelectPatternNote { step, voice },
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
                        apply_op(
                            app,
                            PointerOp::ClickPatternNoteCell {
                                step,
                                midi,
                                voice: None,
                            },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                    }
                }
            }
            PatternHit::RhythmPad { step } => {
                apply_op(app, PointerOp::ToggleRhythmStep { step }, outcome, redraw);
            }
            PatternHit::SourceChip { node_id } => {
                apply_op(app, PointerOp::OpenSourceNode { node_id }, outcome, redraw);
            }
            PatternHit::MaterialTab { tile, tab } => {
                apply_op(
                    app,
                    PointerOp::SetMaterialRackTab { tile, tab },
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageChip { tile, node_id }
            | PatternHit::SideInput { tile, node_id }
            | PatternHit::MonitorHeader { tile, node_id }
            | PatternHit::PatchbayNode { tile, node_id } => {
                apply_op(
                    app,
                    PointerOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: None,
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageBypass { node_id } => {
                apply_op(
                    app,
                    PointerOp::ToggleTransformBypass { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageMonitorPin { tile, node_id }
            | PatternHit::MonitorUnpin { tile, node_id } => {
                apply_op(
                    app,
                    PointerOp::ToggleMaterialStageMonitorPin { tile, node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::AddStage { tile, anchor_node } => {
                apply_op(
                    app,
                    PointerOp::OpenMaterialAddStagePicker { tile, anchor_node },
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
                apply_op(
                    app,
                    PointerOp::OpenMaterialSideInputPicker {
                        tile,
                        target_node,
                        side_index,
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::EditScope { tile, scope } => {
                apply_op(
                    app,
                    PointerOp::SetMaterialEditScope { tile, scope },
                    outcome,
                    redraw,
                );
            }
            PatternHit::ForkCopy { tile, node_id } => {
                apply_op(
                    app,
                    PointerOp::ForkMaterialNode { tile, node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::ClearScopeOverride {
                tile,
                authored_node,
            } => {
                apply_op(
                    app,
                    PointerOp::ClearMaterialScopeOverride {
                        tile,
                        authored_node,
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::UsesBadge { node_id } => {
                apply_op(
                    app,
                    PointerOp::OpenMaterialUsesPicker { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TraceToggle { tile } => {
                apply_op(
                    app,
                    PointerOp::ToggleMaterialTrace { tile },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TraceStep {
                tile,
                node_id,
                step,
            } => {
                apply_op(
                    app,
                    PointerOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: Some(step),
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::NewMaterialButton { tile } => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::NewMaterial { tile: Some(tile) },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::BranchButton { tile, node_id } => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::BranchPattern {
                            tile: Some(tile),
                            node_id,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformBypass { node_id } => {
                apply_op(
                    app,
                    PointerOp::ToggleTransformBypass { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformModeCycle { node_id } => {
                apply_op(
                    app,
                    PointerOp::CycleTransformMode { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformDial { .. } => {}
            PatternHit::ComposeToggle => {
                apply_op(
                    app,
                    PointerOp::TogglePhraseBloom { tile: None },
                    outcome,
                    redraw,
                );
            }
            PatternHit::GhostsToggle => {
                apply_op(app, PointerOp::TogglePatternGhosts, outcome, redraw);
            }
            PatternHit::ComposePetal(index) => {
                apply_op(
                    app,
                    PointerOp::ActivatePatternComposePetal { index },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TupletOption(divisor) => {
                apply_op(
                    app,
                    PointerOp::SelectPatternTupletOption { divisor },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TupletBackdrop => {}
            _ => {}
        }
    }
}
