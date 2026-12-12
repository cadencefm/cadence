use super::*;

/// Sound commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum SoundOp {
    SelectRackTab(RackTab),
    SelectRackModule(usize),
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
                app.workspace.rack_ui_mut().patchbay_cable_id = None;
                if tab == RackTab::Patchbay {
                    if let Some(rack_id) = app.active_voice_rack_id() {
                        if let Some(zone) = app.active_rack_zone(rack_id).cloned() {
                            app.clamp_patchbay_state(&zone);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            Self::SelectRackModule(slot) => {
                app.set_rack_panel_slot(slot);
                Ok(Outcome::default())
            }
            Self::SelectRackZone(index) => {
                if let Some(rack_id) = app.active_voice_rack_id() {
                    app.set_rack_chain_focus(RackRef::Rack(rack_id), RackChainFocus::Overview);
                    if let Some(patch) = app.voice_patch(rack_id).cloned() {
                        app.workspace.rack_ui_mut().zone_cursor = patch.clamp_zone_index(index);
                        app.workspace.rack_ui_mut().kit_grid = false;
                        app.workspace.rack_ui_mut().panel_slot = 0;
                        app.workspace.rack_ui_mut().patchbay_cable_id = None;
                        app.clamp_rack_state(&patch);
                        let len = app.control_descriptors().len();
                        app.workspace.set_control_cursor(
                            app.workspace.control_cursor().min(len.saturating_sub(1)),
                        );
                        app.update_zone_tab_status(rack_id);
                    }
                }
                Ok(Outcome::default())
            }
            Self::ToggleRackModuleBypass { module_id } => {
                let Some(rack_id) = app.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = app.voice_patch(rack_id).and_then(|patch| {
                    let z_idx = patch.clamp_zone_index(app.workspace.rack_ui().zone_cursor);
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
                app.workspace.rack_ui_mut().kit_grid = !app.workspace.rack_ui().kit_grid;
                if app.workspace.rack_ui().kit_grid {
                    app.workspace.rack_ui_mut().tab = RackTab::Panel;
                    app.workspace.rack_ui_mut().panel_slot = 0;
                    app.status = "Kit Zone Grid · click any voice to inspect its circuit".into();
                } else {
                    app.status = "Rack Macro Circuit".into();
                }
                Ok(Outcome::default())
            }
            Self::SelectRackKitZone(index) => {
                if let Some(rack_id) = app.active_voice_rack_id() {
                    if let Some(patch) = app.voice_patch(rack_id).cloned() {
                        app.workspace.rack_ui_mut().zone_cursor = patch.clamp_zone_index(index);
                        app.workspace.rack_ui_mut().tab = RackTab::Panel;
                        app.workspace.rack_ui_mut().panel_slot = 0;
                        app.workspace.rack_ui_mut().kit_grid = false;
                        app.workspace.rack_ui_mut().patchbay_cable_id = None;
                        app.clamp_rack_state(&patch);
                        let len = app.control_descriptors().len();
                        app.workspace.set_control_cursor(
                            app.workspace.control_cursor().min(len.saturating_sub(1)),
                        );
                        app.update_zone_tab_status(rack_id);
                    }
                }
                Ok(Outcome::default())
            }
            Self::FocusRackChain { rack, focus } => {
                if !app.set_rack_chain_focus(rack, focus) {
                    return Ok(Outcome::default());
                }
                app.set_selected_rack(rack);
                app.status = match focus {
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
                };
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
                app.workspace.rack_ui_mut().strip_scroll = first;
                Ok(Outcome::default())
            }
            Self::SelectRackCable(cable_id) => {
                if let Some(rack_id) = app.active_voice_rack_id() {
                    if let Some(zone) = app.active_rack_zone(rack_id).cloned() {
                        if zone.cable(cable_id).is_some() {
                            app.workspace.rack_ui_mut().patchbay_cable_id = Some(cable_id);
                            app.status = app.patchbay_cable_summary(&zone, cable_id);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            Self::SelectPatchbayNode { col, row, open } => {
                let c = col.min(3);
                if !open {
                    if (app.workspace.rack_ui().patchbay_zoom - 1.0).abs() > 1e-4 {
                        let fallback_col = app.workspace.rack_ui().patchbay_col;
                        app.workspace
                            .rack_ui_mut()
                            .patchbay_col_scroll
                            .get_or_insert(fallback_col);
                    }
                    if c != app.workspace.rack_ui().patchbay_col
                        || app.workspace.rack_ui().patchbay_row == 0
                    {
                        app.workspace
                            .rack_ui_mut()
                            .patchbay_row_scroll
                            .get_or_insert(0);
                    }
                }
                app.workspace.rack_ui_mut().patchbay_col = c;
                app.workspace.rack_ui_mut().patchbay_row = row;
                app.workspace.rack_ui_mut().patchbay_cable_id = None;
                if let Some(rack_id) = app.active_voice_rack_id() {
                    if let Some(zone) = app.active_rack_zone(rack_id).cloned() {
                        let focused_mod = app.clamp_patchbay_state(&zone);
                        if open {
                            if let Some(mod_id) = focused_mod {
                                app.focus_rack_module_panel(rack_id, mod_id);
                            }
                        } else {
                            app.update_patchbay_status(&zone);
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
                if app.workspace.rack_ui().patchbay_cable_id == Some(cable_id) {
                    app.workspace.rack_ui_mut().patchbay_cable_id = None;
                }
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
                    if let MixerSlot::Insert(idx) = app.workspace.view().mixer_slot {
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
