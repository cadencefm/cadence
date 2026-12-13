use super::{Click, ClickStep};
use crate::hit::{
    ArrangeHit, BankHit, DevicesHit, EffectHit, GraphHit, HitTarget, MacroHit, MixerHit, OrbitHit,
    PatternHit, RackHit, SampleHit, TakeHit,
};
use crate::pointer::geometry::{
    find_pattern_view_for_tile, find_rack_view_for_tile, pattern_midi_at_y,
    pattern_slot_zoom_scroll, pattern_step_at_x, placement_step_at_x, resolve_arrange_lane_row_at,
};
use cadence_app::pointer::{
    ControlOp, GraphOp, LensOp, MaterialOp, MixerOp, PerformanceOp, SampleOp, ScoreOp, SoundOp,
};
use cadence_app::view::{MixerSlot, RackLensVisualView};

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
    pub(super) fn graph_pick(self, open: bool) -> Option<LensOp> {
        let op = match self.target {
            HitTarget::Graph(
                GraphHit::SignalNode { col, row } | GraphHit::CompNode { col, row },
            ) => GraphOp::SelectNode { col, row, open },
            HitTarget::Graph(GraphHit::SignalCable(index)) => GraphOp::SelectSignalCable { index },
            _ => return None,
        };
        Some(self.frame.lens_source(self.tile?)?.graph(op))
    }

    pub(super) fn sound_pick(self, open: bool) -> Option<LensOp> {
        let HitTarget::Rack(hit) = self.target else {
            return None;
        };
        let voice = || {
            let rack = find_rack_view_for_tile(self.frame, self.tile)?;
            let RackLensVisualView::Voice(voice) = &rack.visual else {
                return None;
            };
            Some(voice)
        };
        let op = match hit {
            RackHit::ModulePill(slot) => SoundOp::SelectRackModule(slot),
            RackHit::ZonePill(idx) => SoundOp::SelectRackZone(idx),
            RackHit::ZoneBlock { zone_id } => {
                SoundOp::SelectRackZone(voice()?.zones.iter().position(|z| z.id == zone_id)?)
            }
            RackHit::PatchbayNode { col, row, .. } => {
                SoundOp::SelectPatchbayNode { col, row, open }
            }
            RackHit::PatchbayPort { module_id, .. } => {
                let node = voice()?
                    .patchbay
                    .nodes
                    .iter()
                    .find(|n| n.module_id == module_id)?;
                SoundOp::SelectPatchbayNode {
                    col: node.col,
                    row: node.row,
                    open,
                }
            }
            RackHit::PatchbayCable { cable_id } => SoundOp::SelectRackCable(cable_id),
            _ => return None,
        };
        Some(self.frame.lens_source(self.tile?)?.sound(op))
    }

    pub(super) fn select(self, emit: &mut impl FnMut(ClickStep)) -> bool {
        let Self {
            target,
            bounds,
            pos,
            tile,
            mods,
            frame,
            ..
        } = self;
        if let Some(op) = self.graph_pick(false).or_else(|| self.sound_pick(false)) {
            emit(ClickStep::Lens(op));
            return true;
        }
        match target {
            HitTarget::Arrange(ArrangeHit::SectionBand { instance_id }) => {
                emit(ClickStep::Score(ScoreOp::SelectArrangeSection {
                    instance_id,
                }));
                true
            }
            HitTarget::Arrange(ArrangeHit::FormSectionCard { section_id, .. }) => {
                emit(ClickStep::Score(ScoreOp::SelectFormSection { section_id }));
                true
            }
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id }) => {
                emit(ClickStep::Score(ScoreOp::SelectArrangeLane { lane_id }));
                true
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], tile, frame) {
                    Some((step, Some((placement_id, start_step)))) => {
                        emit(ClickStep::Score(ScoreOp::SelectArrangePlacement {
                            lane_id,
                            placement_id,
                            start_step,
                        }));
                        emit(ClickStep::Score(ScoreOp::SeekArrangeStep { step }));
                    }
                    Some((step, None)) => {
                        emit(ClickStep::Score(ScoreOp::SelectArrangeLane { lane_id }));
                        emit(ClickStep::Score(ScoreOp::SeekArrangeStep { step }));
                    }
                    None => {
                        emit(ClickStep::Score(ScoreOp::SelectArrangeLane { lane_id }));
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
                emit(ClickStep::Score(ScoreOp::SelectArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                }));
                true
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, voice, midi }) => {
                emit(ClickStep::Material(MaterialOp::ClickPatternNoteCell {
                    step,
                    midi,
                    voice: Some(voice),
                }));
                true
            }
            HitTarget::Pattern(
                PatternHit::NoteResizeRight { step, voice, .. }
                | PatternHit::VelocityStem { step, voice },
            ) => {
                emit(ClickStep::Material(MaterialOp::SelectPatternNote {
                    step,
                    voice,
                }));
                true
            }
            HitTarget::Pattern(PatternHit::ValuePoint { index: step }) => {
                emit(ClickStep::Material(MaterialOp::SelectPatternStep { step }));
                true
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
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
                true
            }
            HitTarget::Pattern(PatternHit::StepRuler | PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    emit(ClickStep::Material(MaterialOp::SelectPatternStep { step }));
                }
                true
            }
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                emit(ClickStep::Control(ControlOp::SelectControlRow(row)));
                true
            }
            HitTarget::Mixer(MixerHit::Strip(rack)) => {
                emit(ClickStep::Mixer(MixerOp::SelectMixerRack(rack)));
                true
            }
            HitTarget::Mixer(MixerHit::Fader(rack)) => {
                emit(ClickStep::Mixer(MixerOp::SelectMixerRack(rack)));
                emit(ClickStep::Mixer(MixerOp::SelectMixerSlot(MixerSlot::Fader)));
                true
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                emit(ClickStep::Mixer(MixerOp::SelectMixerRack(rack)));
                emit(ClickStep::Mixer(MixerOp::SelectMixerSlot(MixerSlot::Pan)));
                true
            }
            HitTarget::Mixer(MixerHit::DetailRow { rack, slot }) => {
                emit(ClickStep::Mixer(MixerOp::SelectMixerRack(rack)));
                emit(ClickStep::Mixer(MixerOp::SelectMixerSlot(slot)));
                true
            }
            HitTarget::Sample(SampleHit::SliceFlag(index)) => {
                self.apply_sample(SampleOp::SelectSampleSlice { index }, emit);
                true
            }
            HitTarget::Bank(BankHit::MaterialRow(index)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectBankMaterial {
                    index,
                    open: false,
                }));
                true
            }
            HitTarget::Macros(MacroHit::Dial(index)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectMacro { index }));
                true
            }
            HitTarget::Macros(MacroHit::BindingRow {
                macro_index,
                binding_index,
            }) => {
                emit(ClickStep::Performance(PerformanceOp::SelectMacroBinding {
                    index: macro_index,
                    binding: binding_index,
                }));
                true
            }
            HitTarget::Devices(DevicesHit::Row(row)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectDevicesRow {
                    row,
                    activate: false,
                }));
                true
            }
            HitTarget::Take(TakeHit::BarCard(bar_index)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectTakeBar {
                    bar_index,
                    modifiers: cadence_app::KeyModifiers::from_flags(
                        mods.shift, mods.ctrl, mods.alt,
                    ),
                }));
                true
            }
            _ => false,
        }
    }

    fn voice_module_slot(self, module: u16) -> Option<usize> {
        let rack = find_rack_view_for_tile(self.frame, self.tile)?;
        let RackLensVisualView::Voice(voice) = &rack.visual else {
            return None;
        };
        voice
            .modules
            .iter()
            .position(|m| m.module_id == Some(module))
    }

    pub(super) fn select_for_radial(self, emit: &mut impl FnMut(ClickStep)) {
        let Self { target, .. } = self;
        if self.select(emit) {
            return;
        }
        match target {
            HitTarget::Rack(
                RackHit::ZoneMute(index) | RackHit::ZoneSolo(index) | RackHit::KitZoneCard(index),
            ) => {
                self.apply_voice(SoundOp::InspectZone(index), emit);
            }
            HitTarget::Rack(RackHit::ModuleBypass(module)) => {
                if let Some(slot) = self.voice_module_slot(module) {
                    self.apply_voice(SoundOp::SelectRackModule(slot), emit);
                }
            }
            HitTarget::Arrange(
                ArrangeHit::LaneMute { lane_id } | ArrangeHit::LaneSolo { lane_id },
            ) => {
                emit(ClickStep::Score(ScoreOp::SelectArrangeLane { lane_id }));
            }
            HitTarget::Pattern(
                PatternHit::NoteBar { step, .. } | PatternHit::RhythmPad { step },
            ) => {
                emit(ClickStep::Material(MaterialOp::SelectPatternStep { step }));
            }
            HitTarget::Mixer(MixerHit::Mute(rack) | MixerHit::Solo(rack)) => {
                emit(ClickStep::Mixer(MixerOp::SelectMixerRack(rack)));
            }
            _ => {}
        }
    }
}
