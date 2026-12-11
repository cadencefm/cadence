use super::*;

impl Click<'_> {
    pub(super) fn sample(
        self,
        h: SampleHit,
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
            SampleHit::WaveformCanvas => {
                if let Some(smp) = find_sample_view_for_tile(frame, tile) {
                    let f = sample_frame_at_x(bounds, pos[0], smp, false);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::MinimapCanvas => {
                if let Some(smp) = find_sample_view_for_tile(frame, tile) {
                    let f = sample_frame_at_x(bounds, pos[0], smp, true);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::ToolbarField(idx) => {
                apply_op(app, PointerOp::SelectSampleToolbar(idx), outcome, redraw);
            }
            SampleHit::ToggleLoop => {
                apply_op(app, PointerOp::CycleSampleLoopMode, outcome, redraw);
            }
            SampleHit::ToggleSnapZero => {
                apply_op(app, PointerOp::ToggleSampleSnapZero, outcome, redraw);
            }
            SampleHit::RiffSyncButton => {
                apply_op(app, PointerOp::WriteSampleRiffMetadata, outcome, redraw);
            }
            SampleHit::WavEditButton => {
                if let Some(smp) = find_sample_view_for_tile(frame, tile) {
                    let center = bounds.center();
                    apply_op(
                        app,
                        PointerOp::OpenRadial {
                            target: RadialTarget::Sample {
                                rack_id: smp.rack_id,
                                zone_id: smp.zone_id,
                                module_id: smp.module_id,
                                slice_index: None,
                            },
                            anchor_x: center[0],
                            anchor_y: center[1],
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::SliceActionButton => {
                apply_op(app, PointerOp::SampleSliceOrKitAction, outcome, redraw);
            }
            SampleHit::Browse => {
                apply_op(app, PointerOp::BrowseSamples, outcome, redraw);
            }
            _ => {}
        }
    }
    pub(super) fn rack(self, h: RackHit, app: &mut App, outcome: &mut Outcome, redraw: &mut bool) {
        let Self {
            bounds,
            pos,
            tile,
            frame,
            ..
        } = self;
        match h {
            RackHit::Tab(tab) => {
                apply_op(app, PointerOp::SelectRackTab(tab), outcome, redraw);
            }
            RackHit::ToggleKitGrid => {
                apply_op(app, PointerOp::ToggleRackKitGrid, outcome, redraw);
            }
            RackHit::KitZoneCard(idx) => {
                apply_op(app, PointerOp::SelectRackKitZone(idx), outcome, redraw);
            }
            RackHit::ChainOverview => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Overview,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ChainOut => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Out,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ChainEffect(device_id) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Effect(device_id),
                        },
                        outcome,
                        redraw,
                    );
                } else {
                    apply_op(app, PointerOp::OpenEffectDevice(device_id), outcome, redraw);
                }
            }
            RackHit::ChainEffectBypass(device_id) => {
                apply_op(
                    app,
                    PointerOp::ToggleEffectBypass { device_id },
                    outcome,
                    redraw,
                );
            }
            RackHit::AddChainEffect => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::OpenRadial {
                            target: RadialTarget::AddRackEffect {
                                rack: inst.rack_ref,
                            },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ModulatorPill(mod_id) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Modulator(mod_id),
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ModulatorBypass(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::ToggleRackModulatorBypass {
                            rack: inst.rack_ref,
                            modulator,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ModulatorTriggerLane(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::CycleRackModulatorTriggerLane {
                            rack: inst.rack_ref,
                            modulator,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::AddModulator => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::OpenRadial {
                            target: RadialTarget::AddRackModulator {
                                rack: inst.rack_ref,
                            },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::AddModLink(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::OpenRadial {
                            target: RadialTarget::AddRackModLink {
                                rack: inst.rack_ref,
                                modulator,
                            },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::RemoveModLink(link) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    apply_op(
                        app,
                        PointerOp::RemoveRackModLink {
                            rack: inst.rack_ref,
                            link,
                        },
                        outcome,
                        redraw,
                    );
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
                    apply_op(
                        app,
                        PointerOp::StepDiscrete { address, delta },
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::OpenSampleDeck { module_id } => {
                apply_op(
                    app,
                    PointerOp::OpenRackSampleDeck { module_id },
                    outcome,
                    redraw,
                );
            }
            RackHit::BrowseModule(slot) => {
                apply_op(app, PointerOp::SelectRackModule(slot), outcome, redraw);
                apply_op(app, PointerOp::BrowseSamples, outcome, redraw);
            }
            RackHit::ScrollQuickStrip { target_first } => {
                apply_op(
                    app,
                    PointerOp::SetRackStripScroll(target_first),
                    outcome,
                    redraw,
                );
            }
            _ => {}
        }
    }
    pub(super) fn reset(self, app: &mut App, outcome: &mut Outcome, redraw: &mut bool) -> bool {
        let Self {
            target,
            tile,
            frame,
            ..
        } = self;
        match target {
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
                if let Some(address) =
                    find_control_view_for_tile(target, tile, frame).and_then(|c| c.address)
                {
                    apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                } else {
                    apply_op(app, PointerOp::ResetFocusedControl, outcome, redraw);
                }
                true
            }
            HitTarget::Mixer(MixerHit::Fader(_) | MixerHit::Pan(_)) => {
                let _ = self.select(app, outcome, redraw);
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                }
                true
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Send(send_idx),
            }) => {
                let _ = self.select(app, outcome, redraw);
                if let Some((address, _)) =
                    resolve_mixer_send_param_for_tile(rack, send_idx, tile, frame)
                {
                    apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                }
                true
            }
            HitTarget::Macros(MacroHit::Dial(index)) => {
                apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::ResetParam {
                        address: ParamRef::Macro { index },
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
                apply_op(app, PointerOp::SelectRackCable(cable_id), outcome, redraw);
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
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
                            apply_op(
                                app,
                                PointerOp::ResetParam {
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
                            apply_op(
                                app,
                                PointerOp::ResetParam {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param: ModuleParam::Resonance,
                                    },
                                },
                                outcome,
                                redraw,
                            );
                            return true;
                        }
                    }
                }
                false
            }
            HitTarget::Rack(RackHit::EnvPoint { .. }) => {
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                    return true;
                }
                false
            }
            HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    for param in [EffectParam::Cutoff, EffectParam::Resonance] {
                        apply_op(
                            app,
                            PointerOp::ResetParam {
                                address: ParamRef::Effect {
                                    device: fx.id,
                                    param,
                                },
                            },
                            outcome,
                            redraw,
                        );
                    }
                    return true;
                }
                false
            }
            HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    for param in [EffectParam::MidFreq, EffectParam::Mid] {
                        apply_op(
                            app,
                            PointerOp::ResetParam {
                                address: ParamRef::Effect {
                                    device: fx.id,
                                    param,
                                },
                            },
                            outcome,
                            redraw,
                        );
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
                    apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                    return true;
                }
                false
            }
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                apply_op(
                    app,
                    PointerOp::ResetSampleToolbar { field_idx },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. }) => {
                apply_op(
                    app,
                    PointerOp::SetPlacementOffset {
                        placement_id,
                        offset_steps: 0,
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                true
            }
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                apply_op(
                    app,
                    PointerOp::ResetParam {
                        address: ParamRef::Node {
                            node: node_id,
                            param,
                        },
                    },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                apply_op(
                    app,
                    PointerOp::DeletePatternNote { step, midi, voice },
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Overlay(OverlayHit::Row(row)) => {
                let can_reset = matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::SongProperties(_) | OverlayView::Settings(_))
                );
                if can_reset {
                    apply_op(app, PointerOp::ResetOverlayRow { row }, outcome, redraw);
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
                    apply_op(app, PointerOp::ResetRadialPetal { index }, outcome, redraw);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}
