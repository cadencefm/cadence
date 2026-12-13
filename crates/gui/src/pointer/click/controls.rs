use super::{Click, ClickStep};
use crate::hit::{
    EffectHit, EqBandKind, HitTarget, MacroHit, MixerHit, OrbitHit, OverlayHit, PatternHit,
    RackHit, RadialHit, SampleHit,
};
use crate::pointer::geometry::{
    find_effect_view_for_tile, find_rack_view_for_tile, find_sample_view_for_tile,
    primary_param_for_hit, primary_param_for_hit_for_tile, resolve_mixer_send_param_for_tile,
    resolve_rack_module_id, sample_frame_at_x,
};
use cadence_app::pointer::{
    ChainOp, ControlOp, DragOp, MaterialOp, OverlayOp, PerformanceOp, RingOp, SampleOp, SheetOp,
    SoundOp,
};
use cadence_app::view::{
    EffectParam, MixerSlot, ModuleKindTag, ModuleParam, OverlayView, ParamRef, RadialPetalKindView,
};
use cadence_app::RadialTarget;

impl RackHit {
    /// Each primary click changes the switch once. Selection and menu
    /// activation can inspect the same control without changing its value.
    pub(super) fn voice_toggle(self) -> Option<SoundOp> {
        match self {
            Self::ModuleBypass(module_id) => Some(SoundOp::ToggleRackModuleBypass { module_id }),
            Self::ZoneMute(zone_index) => Some(SoundOp::ToggleRackZoneMuted { zone_index }),
            Self::ZoneSolo(zone_index) => Some(SoundOp::ToggleRackZoneSolo { zone_index }),
            _ => None,
        }
    }
}

impl Click<'_> {
    pub(super) fn apply_sample(self, action: SampleOp, emit: &mut impl FnMut(ClickStep)) {
        if let Some(source) = self.tile.and_then(|id| self.frame.lens_source(id)) {
            emit(ClickStep::Lens(source.sample(action)));
        }
    }

    pub(super) fn sample(self, h: SampleHit, emit: &mut impl FnMut(ClickStep)) {
        let Self {
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        let action = match h {
            SampleHit::WaveformCanvas | SampleHit::MinimapCanvas => {
                let Some(smp) = find_sample_view_for_tile(frame, tile) else {
                    return;
                };
                SampleOp::SetSampleCursor {
                    frame: sample_frame_at_x(bounds, pos[0], smp, h == SampleHit::MinimapCanvas),
                }
            }
            SampleHit::ToolbarField(idx) => SampleOp::SelectSampleToolbar(idx),
            SampleHit::ToggleLoop => SampleOp::CycleSampleLoopMode,
            SampleHit::ToggleSnapZero => SampleOp::ToggleSampleSnapZero,
            SampleHit::RiffSyncButton => SampleOp::WriteSampleRiffMetadata,
            SampleHit::WavEditButton => {
                let [x, y] = bounds.center();
                SampleOp::OpenWaveEditor { x, y }
            }
            SampleHit::SliceActionButton => SampleOp::SampleSliceOrKitAction,
            SampleHit::Browse => SampleOp::BrowseSamples,
            _ => return,
        };
        self.apply_sample(action, emit);
    }

    pub(super) fn apply_voice(self, action: SoundOp, emit: &mut impl FnMut(ClickStep)) {
        if let Some(source) = self.tile.and_then(|id| self.frame.lens_source(id)) {
            emit(ClickStep::Lens(source.sound(action)));
        }
    }

    pub(super) fn rack(self, h: RackHit, emit: &mut impl FnMut(ClickStep)) {
        let Self {
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        if let Some(action) = h.voice_toggle() {
            self.apply_voice(action, emit);
            return;
        }
        match h {
            RackHit::Tab(tab) => self.apply_voice(SoundOp::SelectRackTab(tab), emit),
            RackHit::ToggleKitGrid => self.apply_voice(SoundOp::ToggleRackKitGrid, emit),
            RackHit::KitZoneCard(idx) => self.apply_voice(SoundOp::SelectRackKitZone(idx), emit),
            RackHit::ChainOverview => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Overview,
                    }));
                }
            }
            RackHit::ChainOut => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Out,
                    }));
                }
            }
            RackHit::ChainEffect(device_id) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Effect(device_id),
                    }));
                } else {
                    emit(ClickStep::Chain(ChainOp::OpenEffectDevice(device_id)));
                }
            }
            RackHit::ChainEffectBypass(device_id) => {
                emit(ClickStep::Chain(ChainOp::ToggleEffectBypass { device_id }));
            }
            RackHit::AddChainEffect => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::AddRackEffect {
                            rack: inst.rack_ref,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }));
                }
            }
            RackHit::ModulatorPill(mod_id) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Modulator(mod_id),
                    }));
                }
            }
            RackHit::ModulatorBypass(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::ToggleRackModulatorBypass {
                        rack: inst.rack_ref,
                        modulator,
                    }));
                }
            }
            RackHit::ModulatorTriggerLane(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::CycleRackModulatorTriggerLane {
                        rack: inst.rack_ref,
                        modulator,
                    }));
                }
            }
            RackHit::AddModulator => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::AddRackModulator {
                            rack: inst.rack_ref,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }));
                }
            }
            RackHit::AddModLink(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::AddRackModLink {
                            rack: inst.rack_ref,
                            modulator,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }));
                }
            }
            RackHit::RemoveModLink(link) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    emit(ClickStep::Chain(ChainOp::RemoveRackModLink {
                        rack: inst.rack_ref,
                        link,
                    }));
                }
            }
            RackHit::ParamDial(address) => {
                // Discrete parameters (e.g. LFO Shape / Sync) step cleanly on single click.
                if address.is_discrete() {
                    let delta: i8 = if pos[0] < bounds.x + bounds.w * 0.35 {
                        -1
                    } else {
                        1
                    };
                    emit(ClickStep::Control(ControlOp::StepDiscrete {
                        address,
                        delta,
                    }));
                }
            }
            RackHit::OpenSampleDeck { module_id } => {
                self.apply_voice(SoundOp::OpenRackSampleDeck { module_id }, emit);
            }
            RackHit::BrowseModule(slot) => {
                self.apply_voice(SoundOp::BrowseRackModule(slot), emit);
            }
            RackHit::ScrollQuickStrip { target_first } => {
                self.apply_voice(SoundOp::SetRackStripScroll(target_first), emit);
            }
            _ => {}
        }
    }

    pub(super) fn reset(self, emit: &mut impl FnMut(ClickStep)) -> bool {
        let Self {
            target,
            tile,
            frame,
            ..
        } = self;
        match target {
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                emit(ClickStep::Control(ControlOp::ResetRow(row)));
                true
            }
            HitTarget::Mixer(MixerHit::Fader(_) | MixerHit::Pan(_)) => {
                let _ = self.select(emit);
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    emit(ClickStep::Control(ControlOp::ResetParam { address }));
                }
                true
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Send(send_idx),
            }) => {
                let _ = self.select(emit);
                if let Some((address, _)) =
                    resolve_mixer_send_param_for_tile(rack, send_idx, tile, frame)
                {
                    emit(ClickStep::Control(ControlOp::ResetParam { address }));
                }
                true
            }
            HitTarget::Macros(MacroHit::Dial(index)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectMacro { index }));
                emit(ClickStep::Control(ControlOp::ResetParam {
                    address: ParamRef::Macro { index },
                }));
                true
            }
            HitTarget::Rack(RackHit::PatchbayCable { .. }) => {
                let _ = self.select(emit);
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    emit(ClickStep::Control(ControlOp::ResetParam { address }));
                }
                true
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
                            emit(ClickStep::Control(ControlOp::ResetParam {
                                address: ParamRef::Module {
                                    rack: rack_id,
                                    zone,
                                    module,
                                    param: ModuleParam::Cutoff,
                                },
                            }));
                            emit(ClickStep::Control(ControlOp::ResetParam {
                                address: ParamRef::Module {
                                    rack: rack_id,
                                    zone,
                                    module,
                                    param: ModuleParam::Resonance,
                                },
                            }));
                            return true;
                        }
                    }
                }
                false
            }
            HitTarget::Rack(RackHit::EnvPoint { .. }) => {
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    emit(ClickStep::Control(ControlOp::ResetParam { address }));
                    return true;
                }
                false
            }
            HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    for param in [EffectParam::Cutoff, EffectParam::Resonance] {
                        emit(ClickStep::Control(ControlOp::ResetParam {
                            address: ParamRef::Effect {
                                device: fx.id,
                                param,
                            },
                        }));
                    }
                    return true;
                }
                false
            }
            HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    for param in [EffectParam::MidFreq, EffectParam::Mid] {
                        emit(ClickStep::Control(ControlOp::ResetParam {
                            address: ParamRef::Effect {
                                device: fx.id,
                                param,
                            },
                        }));
                    }
                    return true;
                }
                false
            }
            HitTarget::Effect(
                EffectHit::EqBandHandle(_)
                | EffectHit::DynamicsThresholdHandle
                | EffectHit::DriveHandle,
            ) => {
                if let Some(address) = primary_param_for_hit(target, frame) {
                    emit(ClickStep::Control(ControlOp::ResetParam { address }));
                    return true;
                }
                false
            }
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                self.apply_sample(SampleOp::ResetSampleToolbar { field_idx }, emit);
                true
            }
            HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. }) => {
                emit(ClickStep::Drag(DragOp::SetPlacementOffset {
                    placement_id,
                    offset_steps: 0,
                }));
                true
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                emit(ClickStep::Control(ControlOp::ResetParam { address }));
                true
            }
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                emit(ClickStep::Control(ControlOp::ResetParam {
                    address: ParamRef::Node {
                        node: node_id,
                        param,
                    },
                }));
                true
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                emit(ClickStep::Material(MaterialOp::DeletePatternNote {
                    step,
                    midi,
                    voice,
                }));
                true
            }
            HitTarget::Overlay(OverlayHit::Row(row)) => {
                let can_reset = matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::SongProperties(_) | OverlayView::Settings(_))
                );
                if can_reset {
                    emit(ClickStep::Sheet(SheetOp::ResetRow(row)));
                    true
                } else {
                    false
                }
            }
            HitTarget::Radial(RadialHit::Petal(index)) => {
                let is_sculpt = matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::Radial(r))
                        if matches!(
                            r.petals.get(index).map(|p| &p.kind),
                            Some(RadialPetalKindView::Sculpt { .. })
                        )
                );
                if is_sculpt {
                    emit(ClickStep::Ring(RingOp::Reset { index }));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}
