use super::*;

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
    pub(super) fn apply_sample(
        self,
        action: SampleOp,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        if let Some(source) = self.tile.and_then(|id| self.frame.lens_source(id)) {
            record_outcome(app.pointer_lens(source.sample(action)), outcome, redraw);
        }
    }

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
        self.apply_sample(action, app, outcome, redraw);
    }
    pub(super) fn apply_voice(
        self,
        action: SoundOp,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        if let Some(source) = self.tile.and_then(|id| self.frame.lens_source(id)) {
            record_outcome(app.pointer_lens(source.sound(action)), outcome, redraw);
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
        if let Some(action) = h.voice_toggle() {
            self.apply_voice(action, app, outcome, redraw);
            return;
        }
        match h {
            RackHit::Tab(tab) => {
                self.apply_voice(SoundOp::SelectRackTab(tab), app, outcome, redraw)
            }
            RackHit::ToggleKitGrid => {
                self.apply_voice(SoundOp::ToggleRackKitGrid, app, outcome, redraw)
            }
            RackHit::KitZoneCard(idx) => {
                self.apply_voice(SoundOp::SelectRackKitZone(idx), app, outcome, redraw)
            }
            RackHit::ChainOverview => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Overview,
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ChainOut => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Out,
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ChainEffect(device_id) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Effect(device_id),
                        }),
                        outcome,
                        redraw,
                    );
                } else {
                    record_outcome(
                        app.pointer_chain(ChainOp::OpenEffectDevice(device_id)),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ChainEffectBypass(device_id) => {
                record_outcome(
                    app.pointer_chain(ChainOp::ToggleEffectBypass { device_id }),
                    outcome,
                    redraw,
                );
            }
            RackHit::AddChainEffect => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_overlay(OverlayOp::OpenRadial {
                            target: RadialTarget::AddRackEffect {
                                rack: inst.rack_ref,
                            },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ModulatorPill(mod_id) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::FocusRackChain {
                            rack: inst.rack_ref,
                            focus: cadence_app::RackChainFocus::Modulator(mod_id),
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ModulatorBypass(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::ToggleRackModulatorBypass {
                            rack: inst.rack_ref,
                            modulator,
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ModulatorTriggerLane(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::CycleRackModulatorTriggerLane {
                            rack: inst.rack_ref,
                            modulator,
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::AddModulator => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_overlay(OverlayOp::OpenRadial {
                            target: RadialTarget::AddRackModulator {
                                rack: inst.rack_ref,
                            },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::AddModLink(modulator) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_overlay(OverlayOp::OpenRadial {
                            target: RadialTarget::AddRackModLink {
                                rack: inst.rack_ref,
                                modulator,
                            },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::RemoveModLink(link) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    record_outcome(
                        app.pointer_chain(ChainOp::RemoveRackModLink {
                            rack: inst.rack_ref,
                            link,
                        }),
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
                    record_outcome(
                        app.pointer_control(ControlOp::StepDiscrete { address, delta }),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::OpenSampleDeck { module_id } => {
                if let Some(source) = tile.and_then(|id| frame.lens_source(id)) {
                    record_outcome(
                        app.pointer_lens(source.sound(SoundOp::OpenRackSampleDeck { module_id })),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::BrowseModule(slot) => {
                if let Some(source) = tile.and_then(|id| frame.lens_source(id)) {
                    record_outcome(
                        app.pointer_lens(source.sound(SoundOp::BrowseRackModule(slot))),
                        outcome,
                        redraw,
                    );
                }
            }
            RackHit::ScrollQuickStrip { target_first } => {
                self.apply_voice(
                    SoundOp::SetRackStripScroll(target_first),
                    app,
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
                record_outcome(
                    app.pointer_control(ControlOp::ResetRow(row)),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Mixer(MixerHit::Fader(_) | MixerHit::Pan(_)) => {
                let _ = self.select(app, outcome, redraw);
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    record_outcome(
                        app.pointer_control(ControlOp::ResetParam { address }),
                        outcome,
                        redraw,
                    );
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
                    record_outcome(
                        app.pointer_control(ControlOp::ResetParam { address }),
                        outcome,
                        redraw,
                    );
                }
                true
            }
            HitTarget::Macros(MacroHit::Dial(index)) => {
                record_outcome(
                    app.pointer_performance(PerformanceOp::SelectMacro { index }),
                    outcome,
                    redraw,
                );
                record_outcome(
                    app.pointer_control(ControlOp::ResetParam {
                        address: ParamRef::Macro { index },
                    }),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::PatchbayCable { .. }) => {
                let _ = self.select(app, outcome, redraw);
                if let Some(address) = primary_param_for_hit_for_tile(target, tile, frame) {
                    record_outcome(
                        app.pointer_control(ControlOp::ResetParam { address }),
                        outcome,
                        redraw,
                    );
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
                            record_outcome(
                                app.pointer_control(ControlOp::ResetParam {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param: ModuleParam::Cutoff,
                                    },
                                }),
                                outcome,
                                redraw,
                            );
                            record_outcome(
                                app.pointer_control(ControlOp::ResetParam {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param: ModuleParam::Resonance,
                                    },
                                }),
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
                    record_outcome(
                        app.pointer_control(ControlOp::ResetParam { address }),
                        outcome,
                        redraw,
                    );
                    return true;
                }
                false
            }
            HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    for param in [EffectParam::Cutoff, EffectParam::Resonance] {
                        record_outcome(
                            app.pointer_control(ControlOp::ResetParam {
                                address: ParamRef::Effect {
                                    device: fx.id,
                                    param,
                                },
                            }),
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
                        record_outcome(
                            app.pointer_control(ControlOp::ResetParam {
                                address: ParamRef::Effect {
                                    device: fx.id,
                                    param,
                                },
                            }),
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
                    record_outcome(
                        app.pointer_control(ControlOp::ResetParam { address }),
                        outcome,
                        redraw,
                    );
                    return true;
                }
                false
            }
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                self.apply_sample(
                    SampleOp::ResetSampleToolbar { field_idx },
                    app,
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. }) => {
                record_outcome(
                    app.pointer_drag(DragOp::SetPlacementOffset {
                        placement_id,
                        offset_steps: 0,
                    }),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                record_outcome(
                    app.pointer_control(ControlOp::ResetParam { address }),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                record_outcome(
                    app.pointer_control(ControlOp::ResetParam {
                        address: ParamRef::Node {
                            node: node_id,
                            param,
                        },
                    }),
                    outcome,
                    redraw,
                );
                true
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                record_outcome(
                    app.pointer_material(MaterialOp::DeletePatternNote { step, midi, voice }),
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
                    act_on_sheet(frame, SheetOp::ResetRow(row), app, outcome, redraw);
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
                    act_on_ring(frame, RingOp::Reset { index }, app, outcome, redraw);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}
