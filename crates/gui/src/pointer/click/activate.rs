use super::{Click, ClickStep};
use crate::hit::{
    ArrangeHit, BankHit, ChromeHit, EffectHit, EqBandKind, GraphHit, HitTarget, MacroHit, MixerHit,
    OrbitHit, PatternHit, RackHit, SampleHit, TakeHit,
};
use crate::pointer::geometry::{
    arrange_step_at_x, find_arrange_view_for_tile, find_control_view_for_tile,
    find_effect_view_for_tile, find_pattern_view_for_tile, find_rack_view_for_tile,
    pattern_midi_at_y, pattern_slot_zoom_scroll, pattern_step_at_x, pattern_value_at_y,
    placement_step_at_x, resolve_arrange_lane_row_at, resolve_rack_module_id,
};
use cadence_app::pointer::{
    ControlOp, DragOp, MaterialOp, MixerOp, PerformanceOp, SampleOp, ScoreOp, WorkspaceOp,
};
use cadence_app::view::{
    EffectParam, EffectVisualView, MixerSlot, ModuleKindTag, ModuleParam, OutParam, ParamRef,
    PatternContentView, RackLensVisualView,
};

impl Click<'_> {
    pub(super) fn activate(self, emit: &mut impl FnMut(ClickStep)) -> bool {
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
                emit(ClickStep::View(WorkspaceOp::ToggleTileZoom(tile)));
                return true;
            }
            HitTarget::Arrange(
                ArrangeHit::SectionBand { instance_id }
                | ArrangeHit::FormSectionCard { instance_id, .. },
            ) => {
                emit(ClickStep::Score(ScoreOp::OpenArrangeSection {
                    instance_id,
                }));
                return true;
            }
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                length_steps,
            }) => {
                emit(ClickStep::Score(ScoreOp::OpenArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step: placement_step_at_x(bounds, pos[0], start_step, length_steps),
                }));
                return true;
            }
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id }) => {
                emit(ClickStep::Score(ScoreOp::OpenArrangeLane { lane_id }));
                return true;
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], tile, frame) {
                    Some((start_step, Some((placement_id, _)))) => {
                        emit(ClickStep::Score(ScoreOp::OpenArrangePlacement {
                            lane_id,
                            placement_id,
                            start_step,
                        }));
                    }
                    Some((step, None)) => {
                        emit(ClickStep::Score(ScoreOp::CreateAndPlacePatternAt {
                            lane_id,
                            step,
                        }));
                    }
                    None => {
                        emit(ClickStep::Score(ScoreOp::OpenArrangeLane { lane_id }));
                    }
                }
                return true;
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                    address,
                }));
                return true;
            }
            HitTarget::Pattern(PatternHit::PatchbayNode { tile, node_id }) => {
                emit(ClickStep::Material(MaterialOp::SelectMaterialStage {
                    tile,
                    node_id,
                    step: None,
                }));
                emit(ClickStep::Material(MaterialOp::SetMaterialRackTab {
                    tile,
                    tab: cadence_app::MaterialRackTab::Panel,
                }));
                return true;
            }
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                    address: ParamRef::Node {
                        node: node_id,
                        param,
                    },
                }));
                return true;
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                emit(ClickStep::Material(MaterialOp::DeletePatternNote {
                    step,
                    midi,
                    voice,
                }));
                return true;
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        emit(ClickStep::Material(MaterialOp::TogglePatternNote {
                            step,
                            midi,
                        }));
                        return true;
                    }
                }
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    if let PatternContentView::Values { unit, range, .. } = &pat.content {
                        let step = pattern_step_at_x(bounds, pos[0], pat);
                        let value = pattern_value_at_y(bounds, pos[1], *unit, *range);
                        emit(ClickStep::Drag(DragOp::SetValuePoint {
                            index: step,
                            value,
                        }));
                        return true;
                    }
                }
            }
            HitTarget::Rack(RackHit::PatchbayNode { .. }) => {
                if let Some(op) = self.sound_pick(true) {
                    emit(ClickStep::Lens(op));
                }
                return true;
            }
            HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
                let _ = self.select(emit);
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let (Some(rack_id), RackLensVisualView::Voice(r)) =
                        (inst.rack_ref.id(), &inst.visual)
                    {
                        emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                            address: ParamRef::Cable {
                                rack: rack_id,
                                zone: r.active_zone_id,
                                cable: cable_id,
                            },
                        }));
                        return true;
                    }
                }
            }
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                if find_control_view_for_tile(target, tile, frame)
                    .is_none_or(|c| !c.steppable || (c.normalized.is_some() && !c.discrete))
                {
                    emit(ClickStep::Control(ControlOp::OpenRow(row)));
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
                            emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                                address: ParamRef::Module {
                                    rack: rack_id,
                                    zone,
                                    module,
                                    param: ModuleParam::Cutoff,
                                },
                            }));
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
                            emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                                address: ParamRef::Module {
                                    rack: rack_id,
                                    zone,
                                    module,
                                    param,
                                },
                            }));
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
                    emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                        address: ParamRef::Effect {
                            device: fx.id,
                            param,
                        },
                    }));
                    return true;
                }
            }
            HitTarget::Mixer(MixerHit::Strip(rack)) => {
                emit(ClickStep::Mixer(MixerOp::OpenRack(rack)));
                return true;
            }
            HitTarget::Mixer(MixerHit::Fader(rack)) => {
                let _ = self.select(emit);
                emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                    address: ParamRef::Out {
                        rack,
                        param: OutParam::Gain,
                    },
                }));
                return true;
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                let _ = self.select(emit);
                emit(ClickStep::Control(ControlOp::OpenParamValueInput {
                    address: ParamRef::Out {
                        rack,
                        param: OutParam::Pan,
                    },
                }));
                return true;
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Insert(idx),
            }) => {
                let _ = self.select(emit);
                emit(ClickStep::Mixer(MixerOp::OpenRackEffect {
                    rack,
                    slot: idx,
                }));
                return true;
            }
            HitTarget::Mixer(MixerHit::DetailRow { .. }) => {
                let _ = self.select(emit);
                emit(ClickStep::Control(ControlOp::OpenCurrent));
                return true;
            }
            HitTarget::Macros(MacroHit::Dial(_) | MacroHit::BindingRow { .. }) => {
                let _ = self.select(emit);
                emit(ClickStep::Performance(PerformanceOp::ActivateMacroFocused));
                return true;
            }
            HitTarget::Take(TakeHit::BarCard(_)) => {
                let _ = self.select(emit);
                emit(ClickStep::Performance(PerformanceOp::KeepTakeSelection));
                return true;
            }
            HitTarget::Bank(BankHit::SectionPill(index)) => {
                emit(ClickStep::Performance(
                    PerformanceOp::OpenBankSectionDetail { index },
                ));
                return true;
            }
            HitTarget::Bank(BankHit::MaterialRow(index)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectBankMaterial {
                    index,
                    open: true,
                }));
                return true;
            }
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                self.apply_sample(SampleOp::OpenSampleToolbarValueInput { field_idx }, emit);
                return true;
            }
            HitTarget::Orbit(OrbitHit::PartPill {
                lane_id,
                placement_id,
                start_step,
            }) => {
                emit(ClickStep::Score(ScoreOp::SelectOrbitPlacement {
                    lane_id,
                    placement_id,
                    start_step,
                    open: true,
                }));
                return true;
            }
            HitTarget::Graph(GraphHit::SignalNode { .. } | GraphHit::CompNode { .. }) => {
                if let Some(op) = self.graph_pick(true) {
                    emit(ClickStep::Lens(op));
                }
                return true;
            }
            _ => {}
        }
        false
    }

    pub(super) fn extend_selection(self, emit: &mut impl FnMut(ClickStep)) -> bool {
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
                emit(ClickStep::Material(
                    MaterialOp::ExtendPatternNoteSelection { step, midi },
                ));
                return true;
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        emit(ClickStep::Material(
                            MaterialOp::ExtendPatternNoteSelection { step, midi },
                        ));
                    } else {
                        emit(ClickStep::Material(
                            MaterialOp::ExtendPatternStepSelection { step },
                        ));
                    }
                    return true;
                }
            }
            HitTarget::Pattern(
                PatternHit::RhythmPad { step } | PatternHit::ValuePoint { index: step },
            ) => {
                emit(ClickStep::Material(
                    MaterialOp::ExtendPatternStepSelection { step },
                ));
                return true;
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    emit(ClickStep::Material(
                        MaterialOp::ExtendPatternStepSelection { step },
                    ));
                    return true;
                }
            }
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                start_step,
                length_steps,
                ..
            }) => {
                emit(ClickStep::Score(ScoreOp::ExtendArrangeSelection {
                    lane_id,
                    start_step,
                    end_step: start_step.saturating_add(length_steps).saturating_sub(1),
                }));
                return true;
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                if let Some((step, pl)) =
                    resolve_arrange_lane_row_at(lane_id, bounds, pos[0], tile, frame)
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
                    emit(ClickStep::Score(ScoreOp::ExtendArrangeSelection {
                        lane_id,
                        start_step: s0,
                        end_step: s1,
                    }));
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
                        emit(ClickStep::Score(ScoreOp::ExtendArrangeSelection {
                            lane_id,
                            start_step: step,
                            end_step: step,
                        }));
                        return true;
                    }
                }
            }
            _ => {}
        }
        false
    }
}
