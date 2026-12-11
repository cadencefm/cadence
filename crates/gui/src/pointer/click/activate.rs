use super::*;

impl Click<'_> {
    pub(super) fn activate(self, app: &mut App, outcome: &mut Outcome, redraw: &mut bool) -> bool {
        let Self {
            target,
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        match target {
            HitTarget::Chrome(ChromeHit::TileHeader(tile)) => {
                apply_op(app, PointerOp::ToggleTileZoom(tile), outcome, redraw);
                return true;
            }
            HitTarget::Arrange(
                ArrangeHit::SectionBand { instance_id }
                | ArrangeHit::FormSectionCard { instance_id, .. },
            ) => {
                apply_op(
                    app,
                    PointerOp::OpenArrangeSection { instance_id },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                length_steps,
            }) => {
                apply_op(
                    app,
                    PointerOp::OpenArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step: placement_step_at_x(bounds, pos[0], start_step, length_steps),
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id }) => {
                apply_op(app, PointerOp::OpenArrangeLane { lane_id }, outcome, redraw);
                return true;
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame) {
                    Some((start_step, Some((placement_id, _)))) => {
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
                    Some((step, None)) => {
                        apply_op(
                            app,
                            PointerOp::CreateAndPlacePatternAt { lane_id, step },
                            outcome,
                            redraw,
                        );
                    }
                    None => {
                        apply_op(app, PointerOp::OpenArrangeLane { lane_id }, outcome, redraw);
                    }
                }
                return true;
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput { address },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Pattern(PatternHit::PatchbayNode { tile, node_id }) => {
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
                apply_op(
                    app,
                    PointerOp::SetMaterialRackTab {
                        tile,
                        tab: cadence_app::MaterialRackTab::Panel,
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput {
                        address: ParamRef::Node {
                            node: node_id,
                            param,
                        },
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                apply_op(
                    app,
                    PointerOp::DeletePatternNote { step, midi, voice },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        apply_op(
                            app,
                            PointerOp::TogglePatternNote { step, midi },
                            outcome,
                            redraw,
                        );
                        return true;
                    }
                }
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    if let PatternContentView::Values { unit, range, .. } = &pat.content {
                        let step = pattern_step_at_x(bounds, pos[0], pat);
                        let value = pattern_value_at_y(bounds, pos[1], *unit, *range);
                        apply_op(
                            app,
                            PointerOp::SetValuePoint { index: step, value },
                            outcome,
                            redraw,
                        );
                        return true;
                    }
                }
            }
            HitTarget::Rack(RackHit::PatchbayNode { col, row, .. }) => {
                apply_op(
                    app,
                    PointerOp::SelectPatchbayNode {
                        col,
                        row,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
                let _ = self.select(app, outcome, redraw);
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let (Some(rack_id), RackLensVisualView::Voice(r)) =
                        (inst.rack_ref.id(), &inst.visual)
                    {
                        apply_op(
                            app,
                            PointerOp::OpenParamValueInput {
                                address: ParamRef::Cable {
                                    rack: rack_id,
                                    zone: r.active_zone_id,
                                    cable: cable_id,
                                },
                            },
                            outcome,
                            redraw,
                        );
                        return true;
                    }
                }
            }
            HitTarget::Rack(RackHit::ControlRow(_))
            | HitTarget::Effect(EffectHit::ControlRow(_)) => {
                if find_control_view_for_tile(target, tile, frame)
                    .is_none_or(|c| !c.steppable || (c.normalized.is_some() && !c.discrete))
                {
                    let _ = self.select(app, outcome, redraw);
                    apply_op(app, PointerOp::OpenFocusedControl, outcome, redraw);
                    return true;
                }
            }
            HitTarget::Rack(RackHit::FilterHandle { module_id }) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let Some(rack_id) = inst.rack_ref.id() {
                        if let Some((zone, module)) = resolve_rack_module_id(
                            inst,
                            module_id,
                            ModuleKindTag::Filter,
                            ModuleParam::Cutoff,
                        ) {
                            apply_op(
                                app,
                                PointerOp::OpenParamValueInput {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param: ModuleParam::Cutoff,
                                    },
                                },
                                outcome,
                                redraw,
                            );
                            return true;
                        }
                    }
                }
            }
            HitTarget::Rack(RackHit::EnvPoint { module_id, stage }) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let Some(rack_id) = inst.rack_ref.id() {
                        if let Some((zone, module)) = resolve_rack_module_id(
                            inst,
                            module_id,
                            ModuleKindTag::Env,
                            ModuleParam::Attack,
                        ) {
                            let param = match stage {
                                0 | 1 => ModuleParam::Attack,
                                2 => ModuleParam::Decay,
                                _ => ModuleParam::Release,
                            };
                            apply_op(
                                app,
                                PointerOp::OpenParamValueInput {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param,
                                    },
                                },
                                outcome,
                                redraw,
                            );
                            return true;
                        }
                    }
                }
            }
            HitTarget::Effect(
                h @ (EffectHit::FilterCutoffHandle
                | EffectHit::EqBandHandle(_)
                | EffectHit::DynamicsThresholdHandle
                | EffectHit::DriveHandle),
            ) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    let param = match h {
                        EffectHit::FilterCutoffHandle => EffectParam::Cutoff,
                        EffectHit::EqBandHandle(EqBandKind::Hpf) => EffectParam::Hpf,
                        EffectHit::EqBandHandle(EqBandKind::Low) => EffectParam::Low,
                        EffectHit::EqBandHandle(EqBandKind::Mid) => EffectParam::MidFreq,
                        EffectHit::EqBandHandle(EqBandKind::High) => EffectParam::High,
                        EffectHit::DynamicsThresholdHandle => match &fx.visual {
                            EffectVisualView::Limiter { .. } => EffectParam::Ceiling,
                            _ => EffectParam::Threshold,
                        },
                        EffectHit::DriveHandle => EffectParam::Drive,
                        _ => unreachable!(),
                    };
                    apply_op(
                        app,
                        PointerOp::OpenParamValueInput {
                            address: ParamRef::Effect {
                                device: fx.id,
                                param,
                            },
                        },
                        outcome,
                        redraw,
                    );
                    return true;
                }
            }
            HitTarget::Mixer(MixerHit::Strip(rack)) => {
                apply_op(app, PointerOp::OpenRack(rack), outcome, redraw);
                return true;
            }
            HitTarget::Mixer(MixerHit::Fader(rack)) => {
                let _ = self.select(app, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput {
                        address: ParamRef::Out {
                            rack,
                            param: OutParam::Gain,
                        },
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                let _ = self.select(app, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput {
                        address: ParamRef::Out {
                            rack,
                            param: OutParam::Pan,
                        },
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Insert(idx),
            }) => {
                let _ = self.select(app, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRackEffect { rack, slot: idx },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Mixer(MixerHit::DetailRow { .. }) => {
                let _ = self.select(app, outcome, redraw);
                apply_op(app, PointerOp::OpenFocusedControl, outcome, redraw);
                return true;
            }
            HitTarget::Macros(MacroHit::Dial(_) | MacroHit::BindingRow { .. }) => {
                let _ = self.select(app, outcome, redraw);
                apply_op(app, PointerOp::ActivateMacroFocused, outcome, redraw);
                return true;
            }
            HitTarget::Take(TakeHit::BarCard(_)) => {
                let _ = self.select(app, outcome, redraw);
                apply_op(app, PointerOp::KeepTakeSelection, outcome, redraw);
                return true;
            }
            HitTarget::Bank(BankHit::SectionPill(index)) => {
                apply_op(
                    app,
                    PointerOp::OpenBankSectionDetail { index },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Bank(BankHit::MaterialRow(index)) => {
                apply_op(
                    app,
                    PointerOp::SelectBankMaterial { index, open: true },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                apply_op(
                    app,
                    PointerOp::OpenSampleToolbarValueInput { field_idx },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Orbit(OrbitHit::PartPill {
                lane_id,
                placement_id,
                start_step,
            }) => {
                apply_op(
                    app,
                    PointerOp::SelectOrbitPlacement {
                        lane_id,
                        placement_id,
                        start_step,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Graph(GraphHit::SignalNode { col, row }) => {
                apply_op(
                    app,
                    PointerOp::SelectGraphNode {
                        col,
                        row,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Graph(GraphHit::CompNode { col, row }) => {
                apply_op(
                    app,
                    PointerOp::SelectCompositionNode {
                        col,
                        row,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            _ => {}
        }
        false
    }
    pub(super) fn extend_selection(
        self,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) -> bool {
        let Self {
            target,
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        match target {
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) => {
                apply_op(
                    app,
                    PointerOp::ExtendPatternNoteSelection { step, midi },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        apply_op(
                            app,
                            PointerOp::ExtendPatternNoteSelection { step, midi },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(
                            app,
                            PointerOp::ExtendPatternStepSelection { step },
                            outcome,
                            redraw,
                        );
                    }
                    return true;
                }
            }
            HitTarget::Pattern(
                PatternHit::RhythmPad { step } | PatternHit::ValuePoint { index: step },
            ) => {
                apply_op(
                    app,
                    PointerOp::ExtendPatternStepSelection { step },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    apply_op(
                        app,
                        PointerOp::ExtendPatternStepSelection { step },
                        outcome,
                        redraw,
                    );
                    return true;
                }
            }
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                start_step,
                length_steps,
                ..
            }) => {
                apply_op(
                    app,
                    PointerOp::ExtendArrangeSelection {
                        lane_id,
                        start_step,
                        end_step: start_step.saturating_add(length_steps).saturating_sub(1),
                    },
                    outcome,
                    redraw,
                );
                return true;
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                if let Some((step, pl)) =
                    resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame)
                {
                    let (s0, s1) = match pl {
                        Some((pid, pstart)) => {
                            let len = find_arrange_view_for_tile(frame, tile)
                                .and_then(|a| a.lanes.iter().find(|l| l.id == lane_id))
                                .and_then(|l| l.placements.iter().find(|p| p.id == pid))
                                .map_or(1, |p| p.length_steps);
                            (pstart, pstart.saturating_add(len).saturating_sub(1))
                        }
                        None => (step, step),
                    };
                    apply_op(
                        app,
                        PointerOp::ExtendArrangeSelection {
                            lane_id,
                            start_step: s0,
                            end_step: s1,
                        },
                        outcome,
                        redraw,
                    );
                    return true;
                }
            }
            HitTarget::Arrange(ArrangeHit::TimelineBody) => {
                if let Some(arr) = find_arrange_view_for_tile(frame, tile) {
                    if let Some(lane_id) = arr
                        .selected_lane
                        .or_else(|| arr.lanes.first().map(|l| l.id))
                    {
                        let step = arrange_step_at_x(bounds, pos[0], arr);
                        apply_op(
                            app,
                            PointerOp::ExtendArrangeSelection {
                                lane_id,
                                start_step: step,
                                end_step: step,
                            },
                            outcome,
                            redraw,
                        );
                        return true;
                    }
                }
            }
            _ => {}
        }
        false
    }
}
