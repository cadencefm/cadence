use super::*;

pub(super) fn is_reanchorable_sibling_hit(target: HitTarget) -> bool {
    matches!(
        target,
        HitTarget::Arrange(
            ArrangeHit::Placement { .. }
                | ArrangeHit::PlacementResizeRight { .. }
                | ArrangeHit::LaneHeader { .. }
                | ArrangeHit::LaneTimelineRow { .. }
                | ArrangeHit::LaneMute { .. }
                | ArrangeHit::LaneSolo { .. }
                | ArrangeHit::SectionBand { .. }
                | ArrangeHit::FormSectionCard { .. }
        ) | HitTarget::Pattern(
            PatternHit::NoteBar { .. }
                | PatternHit::NoteResizeRight { .. }
                | PatternHit::VelocityStem { .. }
                | PatternHit::RhythmPad { .. }
                | PatternHit::ValuePoint { .. }
                | PatternHit::SourceChip { .. }
                | PatternHit::StageChip { .. }
                | PatternHit::SideInput { .. }
                | PatternHit::MonitorHeader { .. }
                | PatternHit::PatchbayNode { .. }
                | PatternHit::TransformDial { .. }
                | PatternHit::ComposeToggle
                | PatternHit::GhostsToggle
                | PatternHit::ComposePetal(_)
                | PatternHit::TupletOption(_)
                | PatternHit::TupletBackdrop
        ) | HitTarget::Rack(
            RackHit::ModulePill(_)
                | RackHit::ZonePill(_)
                | RackHit::ZoneBlock { .. }
                | RackHit::PatchbayNode { .. }
                | RackHit::PatchbayPort { .. }
                | RackHit::PatchbayCable { .. }
                | RackHit::ControlRow(_)
                | RackHit::ParamDial(_)
        ) | HitTarget::Effect(EffectHit::ControlRow(_))
            | HitTarget::Mixer(
                MixerHit::Strip(_)
                    | MixerHit::Fader(_)
                    | MixerHit::Pan(_)
                    | MixerHit::Mute(_)
                    | MixerHit::Solo(_)
                    | MixerHit::DetailRow { .. }
            )
            | HitTarget::Sample(SampleHit::SliceFlag(_))
            | HitTarget::Bank(
                BankHit::LaunchSlot { .. } | BankHit::MaterialRow(_) | BankHit::SectionPill(_)
            )
            | HitTarget::Graph(
                GraphHit::SignalNode { .. } | GraphHit::SignalCable(_) | GraphHit::CompNode { .. }
            )
            | HitTarget::Macros(MacroHit::Dial(_) | MacroHit::BindingRow { .. })
            | HitTarget::Devices(DevicesHit::Row(_))
            | HitTarget::Orbit(OrbitHit::PartPill { .. })
            | HitTarget::Take(TakeHit::BarCard(_))
    )
}

impl Click<'_> {
    pub(super) fn select(self, app: &mut App, outcome: &mut Outcome, redraw: &mut bool) -> bool {
        let Self {
            target,
            bounds,
            pos,
            tile,
            mods,
            frame,
            ..
        } = self;
        match target {
            HitTarget::Arrange(ArrangeHit::SectionBand { instance_id }) => {
                apply_op(
                    app,
                    PointerOp::SelectArrangeSection { instance_id },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Arrange(ArrangeHit::FormSectionCard { section_id, .. }) => {
                apply_op(
                    app,
                    PointerOp::SelectFormSection { section_id },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id }) => {
                apply_op(
                    app,
                    PointerOp::SelectArrangeLane { lane_id },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame) {
                    Some((step, Some((placement_id, start_step)))) => {
                        apply_op(
                            app,
                            PointerOp::SelectArrangePlacement {
                                lane_id,
                                placement_id,
                                start_step,
                            },
                            outcome,
                            redraw,
                        );
                        apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                    }
                    Some((step, None)) => {
                        apply_op(
                            app,
                            PointerOp::SelectArrangeLane { lane_id },
                            outcome,
                            redraw,
                        );
                        apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                    }
                    None => {
                        apply_op(
                            app,
                            PointerOp::SelectArrangeLane { lane_id },
                            outcome,
                            redraw,
                        );
                    }
                }
                true
            }
            HitTarget::Arrange(
                ArrangeHit::Placement {
                    lane_id,
                    placement_id,
                    start_step,
                    length_steps,
                }
                | ArrangeHit::PlacementResizeRight {
                    lane_id,
                    placement_id,
                    start_step,
                    length_steps,
                },
            ) => {
                let start_step = if matches!(
                    target,
                    HitTarget::Arrange(ArrangeHit::PlacementResizeRight { .. })
                ) {
                    start_step.saturating_add(length_steps.saturating_sub(1))
                } else {
                    placement_step_at_x(bounds, pos[0], start_step, length_steps)
                };
                apply_op(
                    app,
                    PointerOp::SelectArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, voice, midi }) => {
                apply_op(
                    app,
                    PointerOp::ClickPatternNoteCell {
                        step,
                        midi,
                        voice: Some(voice),
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Pattern(
                PatternHit::NoteResizeRight { step, .. }
                | PatternHit::VelocityStem { step, .. }
                | PatternHit::ValuePoint { index: step },
            ) => {
                apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                true
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, None);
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
                true
            }
            HitTarget::Pattern(PatternHit::StepRuler | PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                }
                true
            }
            HitTarget::Rack(RackHit::ModulePill(slot)) => {
                apply_op(app, PointerOp::SelectRackModule(slot), outcome, redraw);
                true
            }
            HitTarget::Rack(RackHit::ModuleBypass(module_id)) => {
                apply_op(
                    app,
                    PointerOp::ToggleRackModuleBypass { module_id },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::ZonePill(idx)) => {
                apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
                true
            }
            HitTarget::Rack(RackHit::ZoneMute(zone_index)) => {
                apply_op(
                    app,
                    PointerOp::ToggleRackZoneMuted { zone_index },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::ZoneSolo(zone_index)) => {
                apply_op(
                    app,
                    PointerOp::ToggleRackZoneSolo { zone_index },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::ZoneBlock { zone_id }) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let RackLensVisualView::Voice(rack) = &inst.visual {
                        if let Some(idx) = rack.zones.iter().position(|z| z.id == zone_id) {
                            apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
                        }
                    }
                }
                true
            }
            HitTarget::Rack(RackHit::PatchbayNode { col, row, .. }) => {
                apply_op(
                    app,
                    PointerOp::SelectPatchbayNode {
                        col,
                        row,
                        open: false,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::PatchbayPort { module_id, .. }) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let RackLensVisualView::Voice(rack) = &inst.visual {
                        if let Some(node) = rack
                            .patchbay
                            .nodes
                            .iter()
                            .find(|n| n.module_id == module_id)
                        {
                            apply_op(
                                app,
                                PointerOp::SelectPatchbayNode {
                                    col: node.col,
                                    row: node.row,
                                    open: false,
                                },
                                outcome,
                                redraw,
                            );
                        }
                    }
                }
                true
            }
            HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
                apply_op(app, PointerOp::SelectRackCable(cable_id), outcome, redraw);
                true
            }
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
                true
            }
            HitTarget::Mixer(MixerHit::Strip(rack)) => {
                apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
                true
            }
            HitTarget::Mixer(MixerHit::Fader(rack)) => {
                apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::SelectMixerSlot(MixerSlot::Fader),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::SelectMixerSlot(MixerSlot::Pan),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Mixer(MixerHit::DetailRow { rack, slot }) => {
                apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
                apply_op(app, PointerOp::SelectMixerSlot(slot), outcome, redraw);
                true
            }
            HitTarget::Sample(SampleHit::SliceFlag(index)) => {
                apply_op(app, PointerOp::SelectSampleSlice { index }, outcome, redraw);
                true
            }
            HitTarget::Bank(BankHit::MaterialRow(index)) => {
                apply_op(
                    app,
                    PointerOp::SelectBankMaterial { index, open: false },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Graph(GraphHit::SignalNode { col, row }) => {
                apply_op(
                    app,
                    PointerOp::SelectGraphNode {
                        col,
                        row,
                        open: false,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Graph(GraphHit::SignalCable(index)) => {
                apply_op(app, PointerOp::SelectSignalCable { index }, outcome, redraw);
                true
            }
            HitTarget::Graph(GraphHit::CompNode { col, row }) => {
                apply_op(
                    app,
                    PointerOp::SelectCompositionNode {
                        col,
                        row,
                        open: false,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Macros(MacroHit::Dial(index)) => {
                apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
                true
            }
            HitTarget::Macros(MacroHit::BindingRow {
                macro_index,
                binding_index,
            }) => {
                apply_op(
                    app,
                    PointerOp::SelectMacroBinding {
                        index: macro_index,
                        binding: binding_index,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Devices(DevicesHit::Row(row)) => {
                apply_op(
                    app,
                    PointerOp::SelectDevicesRow {
                        row,
                        activate: false,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Take(TakeHit::BarCard(bar_index)) => {
                apply_op(
                    app,
                    PointerOp::SelectTakeBar {
                        bar_index,
                        extend_mark: mods.shift,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            _ => false,
        }
    }
    pub(super) fn select_for_radial(self, app: &mut App, outcome: &mut Outcome, redraw: &mut bool) {
        let Self { target, .. } = self;
        if self.select(app, outcome, redraw) {
            return;
        }
        match target {
            HitTarget::Arrange(
                ArrangeHit::LaneMute { lane_id } | ArrangeHit::LaneSolo { lane_id },
            ) => {
                apply_op(
                    app,
                    PointerOp::SelectArrangeLane { lane_id },
                    outcome,
                    redraw,
                );
            }
            HitTarget::Pattern(
                PatternHit::NoteBar { step, .. } | PatternHit::RhythmPad { step },
            ) => {
                apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
            }
            HitTarget::Mixer(MixerHit::Mute(rack) | MixerHit::Solo(rack)) => {
                apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
            }
            _ => {}
        }
    }
}
