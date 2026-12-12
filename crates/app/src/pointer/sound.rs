use super::*;

/// Sound commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum SoundOp {
    SelectRackTab(RackTab),
    SelectRackModule(usize),
    BrowseRackModule(usize),
    SelectRackZone(usize),
    ToggleRackModuleBypass {
        module_id: u16,
    },
    ToggleRackZoneMuted {
        zone_index: usize,
    },
    ToggleRackZoneSolo {
        zone_index: usize,
    },
    ToggleRackKitGrid,
    SelectRackKitZone(usize),
    FocusRackChain {
        rack: RackRef,
        focus: crate::RackChainFocus,
    },
    ToggleRackModulatorBypass {
        rack: RackRef,
        modulator: u16,
    },
    CycleRackModulatorTriggerLane {
        rack: RackRef,
        modulator: u16,
    },
    RemoveRackModulator {
        rack: RackRef,
        modulator: u16,
    },
    RemoveRackModLink {
        rack: RackRef,
        link: u16,
    },
    ToggleEffectBypass {
        device_id: Id,
    },
    OpenEffectDevice(Id),
    OpenRackSampleDeck {
        module_id: u16,
    },
    SetRackStripScroll(usize),
    SelectRackCable(u16),
    SelectPatchbayNode {
        col: usize,
        row: usize,
        open: bool,
    },
    ConnectRackCable {
        from_module: u16,
        to_module: u16,
        to_port_index: Option<u8>,
    },
    DisconnectRackCable {
        cable_id: u16,
    },
    ToggleFocusedEffectBypass,
}

impl SoundOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::SelectRackTab(tab) => {
                app.set_rack_tab(tab);
                Ok(Outcome::default())
            }
            Self::SelectRackModule(slot) | Self::BrowseRackModule(slot) => {
                app.set_rack_panel_slot(slot);
                if matches!(self, Self::BrowseRackModule(_)) {
                    return app.browse_samples();
                }
                Ok(Outcome::default())
            }
            Self::SelectRackZone(index) | Self::SelectRackKitZone(index) => {
                if let Some(rack_id) = app.active_voice_rack_id() {
                    let tab = matches!(self, Self::SelectRackKitZone(_)).then_some(RackTab::Panel);
                    app.select_zone_index(rack_id, index, tab);
                    app.update_zone_tab_status(rack_id);
                }
                Ok(Outcome::default())
            }
            Self::ToggleRackModuleBypass { module_id } => {
                let Some(rack_id) = app.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = app.voice_patch(rack_id).and_then(|patch| {
                    let z_idx = app.active_zone_index(rack_id, patch);
                    let z = patch.zones.get(z_idx)?;
                    let m = z.module(module_id)?;
                    Some((z.id, m.bypassed, m.kind.tag().is_bypassable()))
                });
                let Some((zone_id, bypassed, bypassable)) = target else {
                    return Ok(Outcome::default());
                };
                if !bypassable {
                    let rack = RackRef::Rack(rack_id);
                    return app.set_rack_muted(rack, !app.doc.flags().rack_muted(rack));
                }
                app.apply_rack_set_module_bypass(rack_id, zone_id, module_id, !bypassed)
            }
            Self::ToggleRackZoneMuted { zone_index } => {
                let Some(rack_id) = app.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = app
                    .voice_patch(rack_id)
                    .and_then(|patch| patch.zones.get(zone_index))
                    .map(|z| (z.id, z.muted));
                let Some((zone_id, muted)) = target else {
                    return Ok(Outcome::default());
                };
                app.apply_rack_set_zone_muted(rack_id, zone_id, !muted)
            }
            Self::ToggleRackZoneSolo { zone_index } => {
                let Some(rack_id) = app.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = app
                    .voice_patch(rack_id)
                    .and_then(|patch| patch.zones.get(zone_index))
                    .map(|z| (z.id, z.solo));
                let Some((zone_id, solo)) = target else {
                    return Ok(Outcome::default());
                };
                app.apply_rack_set_zone_solo(rack_id, zone_id, !solo)
            }
            Self::ToggleRackKitGrid => {
                if let Some(show) = app.workspace.toggle_kit_grid(app.doc.project()) {
                    app.feedback.show(if show {
                        "Kit Zone Grid · click any voice to inspect its circuit".into()
                    } else {
                        "Rack Macro Circuit".into()
                    });
                }
                Ok(Outcome::default())
            }
            Self::FocusRackChain { rack, focus } => {
                if !app.set_rack_chain_focus(rack, focus) {
                    return Ok(Outcome::default());
                }
                app.set_selected_rack(rack);
                app.feedback.show(match focus {
                    RackChainFocus::Overview => {
                        format!("{} · Chain Overview", app.rack_name(rack))
                    }
                    RackChainFocus::Out => format!("{} · Out Strip", app.rack_name(rack)),
                    RackChainFocus::Effect(id) => app.effect(id).map_or_else(
                        || format!("{} · Effect #{id}", app.rack_name(rack)),
                        |(_, d)| format!("{} · {}", app.rack_name(rack), d.name),
                    ),
                    RackChainFocus::Modulator(mid) => app
                        .rack_ref(rack)
                        .and_then(|r| r.modulator(mid))
                        .map_or_else(
                            || format!("{} · Modulator #{mid}", app.rack_name(rack)),
                            |m| format!("{} · {}", app.rack_name(rack), m.name),
                        ),
                });
                Ok(Outcome::default())
            }
            Self::ToggleRackModulatorBypass { rack, modulator } => {
                app.toggle_entity_bypass(EntityRef::RackMod { rack, modulator })
            }
            Self::CycleRackModulatorTriggerLane { rack, modulator } => {
                let Some(cur_lane) = app
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .map(|m| m.trigger_lane)
                else {
                    return Ok(Outcome::default());
                };
                let lane_ids: Vec<Id> = app.doc.project().lanes.iter().map(|l| l.id).collect();
                let next_lane = match cur_lane {
                    None => lane_ids.first().copied(),
                    Some(lid) => lane_ids
                        .iter()
                        .position(|&x| x == lid)
                        .and_then(|idx| lane_ids.get(idx + 1).copied()),
                };
                app.apply_rack_set_modulator_trigger_lane(rack, modulator, next_lane)
            }
            Self::RemoveRackModulator { rack, modulator } => {
                app.apply_rack_remove_modulator(rack, modulator)
            }
            Self::RemoveRackModLink { rack, link } => app.apply_rack_remove_mod_link(rack, link),
            Self::ToggleEffectBypass { device_id } => app.toggle_effect_bypass(device_id),
            Self::OpenEffectDevice(device_id) => {
                if app.effect(device_id).is_some() {
                    app.open_effect(device_id)?;
                }
                Ok(Outcome::default())
            }
            Self::OpenRackSampleDeck { module_id } => {
                if let Some(rack_id) = app.active_voice_rack_id() {
                    if let Some(zone_id) = app.active_rack_zone(rack_id).map(|z| z.id) {
                        return app.open_sample_deck_for(rack_id, zone_id, module_id);
                    }
                }
                Ok(Outcome::default())
            }
            Self::SetRackStripScroll(first) => {
                app.workspace.set_rack_strip(app.doc.project(), first);
                Ok(Outcome::default())
            }
            Self::SelectRackCable(cable_id) => {
                if let Some((rack, zone)) = app
                    .active_voice_rack_id()
                    .and_then(|rack| app.active_rack_zone(rack).map(|z| (rack, z.id)))
                {
                    if app
                        .workspace
                        .select_patchbay_cable(app.doc.project(), rack, zone, cable_id)
                    {
                        app.update_patchbay_status(rack);
                    }
                }
                Ok(Outcome::default())
            }
            Self::SelectPatchbayNode { col, row, open } => {
                if let Some(rack) = app.active_voice_rack_id() {
                    if let Some(module) =
                        app.workspace
                            .select_patchbay_node(app.doc.project(), rack, col, row)
                    {
                        if open {
                            app.focus_rack_module_panel(rack, module);
                        } else {
                            app.update_patchbay_status(rack);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            Self::ConnectRackCable {
                from_module,
                to_module,
                to_port_index,
            } => Self::connect_rack_cable(app, from_module, to_module, to_port_index),
            Self::DisconnectRackCable { cable_id } => {
                let rack_id = app.active_voice_rack_id().context("Select a Voice Rack")?;
                let zone_id = app
                    .active_rack_zone(rack_id)
                    .context("Active rack zone missing")?
                    .id;
                app.apply_rack_disconnect_cable(rack_id, zone_id, cable_id)
            }
            Self::ToggleFocusedEffectBypass => {
                if let Detail::Effect(device) = app.detail() {
                    return app.toggle_effect_bypass(device);
                }
                if let Detail::Rack(rack) = app.detail() {
                    if let RackChainFocus::Effect(device) = app.rack_chain_focus(rack) {
                        return app.toggle_effect_bypass(device);
                    }
                }
                if app.mixer_canvas_focused() {
                    app.clamp_mixer_slot();
                    if let MixerSlot::Insert(idx) = app.mixer_ui().slot() {
                        if let Some(device) = app.mixer_focused_insert(idx) {
                            return app.toggle_effect_bypass(device);
                        }
                    }
                }
                Ok(Outcome::default())
            }
        }
    }
    fn connect_rack_cable(
        app: &mut App,
        from_module: u16,
        to_module: u16,
        to_port_index: Option<u8>,
    ) -> Result<Outcome> {
        ensure!(from_module != to_module, "Cannot patch a module to itself");
        let rack_id = app.active_voice_rack_id().context("Select a Voice Rack")?;
        let zone = app
            .active_rack_zone(rack_id)
            .context("Active rack zone missing")?
            .clone();
        let from_kind = zone
            .module(from_module)
            .with_context(|| format!("Source module m{from_module} missing"))?
            .kind
            .tag();
        let to_kind = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?
            .kind
            .tag();
        ensure!(
            from_kind.has_output(),
            "Module '{}' has no patchable output",
            from_kind.label()
        );
        let to_port = to_port_index
            .and_then(|idx| to_kind.in_ports().get(usize::from(idx)).copied())
            .or_else(|| to_kind.default_in_port(from_kind))
            .with_context(|| {
                format!("Module '{}' has no patchable input ports", to_kind.label())
            })?;
        let amount = cable_default_amount(to_kind, to_port);
        app.apply_rack_connect_cable(rack_id, zone.id, from_module, to_module, to_port, amount)
    }
}
