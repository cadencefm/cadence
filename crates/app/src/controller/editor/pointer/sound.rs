use super::*;
use crate::live_session::MixFlag;

/// Voice operations require the rack and zone captured by [`LensSource`].
#[derive(Clone, Debug, PartialEq)]
pub enum SoundOp {
    SelectRackTab(RackTab),
    SelectRackModule(usize),
    BrowseRackModule(usize),
    SelectRackZone(usize),
    InspectZone(usize),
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
}
impl SoundOp {
    pub(super) fn dispatch(self, app: &mut App, rack: Id, zone: u16) -> Result<Outcome> {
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
            Self::InspectZone(index) => {
                app.editor.workspace.select_zone(
                    app.playback.project(),
                    rack,
                    crate::workspace::ZoneChoice::Inspect(index),
                    None,
                );
                Ok(Outcome::default())
            }
            Self::SelectRackZone(index) | Self::SelectRackKitZone(index) => {
                let tab = matches!(self, Self::SelectRackKitZone(_)).then_some(RackTab::Panel);
                app.select_zone_index(rack, index, tab);
                app.update_zone_tab_status(rack);
                Ok(Outcome::default())
            }
            Self::ToggleRackModuleBypass { module_id } => app.apply(
                BypassTarget::Module {
                    rack,
                    zone,
                    module: module_id,
                }
                .toggle(),
            ),
            Self::ToggleRackZoneMuted { zone_index } | Self::ToggleRackZoneSolo { zone_index } => {
                let Some(zone) = app.voice_patch(rack).and_then(|p| p.zones.get(zone_index)) else {
                    return Ok(Outcome::default());
                };
                let flag = if matches!(self, Self::ToggleRackZoneMuted { .. }) {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                app.apply(
                    MixTarget::Zone {
                        rack,
                        zone: zone.id,
                    }
                    .toggle(flag),
                )
            }
            Self::ToggleRackKitGrid => {
                if let Some(show) = app.editor.workspace.toggle_kit_grid(app.playback.project()) {
                    app.set_status(if show {
                        "Kit Zone Grid · click any voice to inspect its circuit"
                    } else {
                        "Rack Macro Circuit"
                    });
                }
                Ok(Outcome::default())
            }
            Self::OpenRackSampleDeck { module_id } => {
                app.open_sample_deck_for(rack, zone, module_id)
            }
            Self::SetRackStripScroll(first) => {
                app.editor
                    .workspace
                    .set_rack_strip(app.playback.project(), first);
                Ok(Outcome::default())
            }
            Self::SelectRackCable(cable_id) => {
                if app.editor.workspace.select_patchbay_cable(
                    app.playback.project(),
                    rack,
                    zone,
                    cable_id,
                ) {
                    app.update_patchbay_status(rack);
                }
                Ok(Outcome::default())
            }
            Self::SelectPatchbayNode { col, row, open } => {
                if let Some(module) = app.editor.workspace.select_patchbay_node(
                    app.playback.project(),
                    rack,
                    col,
                    row,
                ) {
                    if open {
                        app.focus_rack_module_panel(rack, module);
                    } else {
                        app.update_patchbay_status(rack);
                    }
                }
                Ok(Outcome::default())
            }
            Self::ConnectRackCable {
                from_module,
                to_module,
                to_port_index,
            } => Self::connect_rack_cable(app, rack, zone, from_module, to_module, to_port_index),
            Self::DisconnectRackCable { cable_id } => app.apply(Action::RackDisconnectCable {
                rack,
                zone,
                cable: cable_id,
            }),
        }
    }

    fn connect_rack_cable(
        app: &mut App,
        rack_id: Id,
        zone_id: u16,
        from_module: u16,
        to_module: u16,
        to_port_index: Option<u8>,
    ) -> Result<Outcome> {
        ensure!(from_module != to_module, "Cannot patch a module to itself");
        let zone = app
            .voice_patch(rack_id)
            .and_then(|v| v.zone(zone_id))
            .context("Active rack zone missing")?;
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
        let to_port = match to_port_index {
            Some(index) => to_kind
                .in_ports()
                .get(usize::from(index))
                .copied()
                .with_context(|| format!("Input {index} missing on {}", to_kind.label()))?,
            None => to_kind.default_in_port(from_kind).with_context(|| {
                format!("Module '{}' has no patchable input ports", to_kind.label())
            })?,
        };
        let amount = cable_default_amount(to_kind, to_port);
        app.apply(Action::RackConnectCable {
            rack: rack_id,
            zone: zone.id,
            from_module,
            to_module,
            to_port,
            amount,
        })
    }
}

/// Operations on the rack processor chain and its effect controls.
#[derive(Clone, Debug, PartialEq)]
pub enum ChainOp {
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
    ToggleFocusedEffectBypass,
}

impl ChainOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::FocusRackChain { rack, focus } => {
                if !app.set_rack_chain_focus(rack, focus) {
                    return Ok(Outcome::default());
                }
                app.set_selected_rack(rack);
                app.set_status(match focus {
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
                app.apply(BypassTarget::RackMod { rack, modulator }.toggle())
            }
            Self::CycleRackModulatorTriggerLane { rack, modulator } => {
                let Some(cur_lane) = app
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .map(|m| m.trigger_lane)
                else {
                    return Ok(Outcome::default());
                };
                let lane_ids: Vec<Id> = app.project().lanes.iter().map(|l| l.id).collect();
                let next_lane = match cur_lane {
                    None => lane_ids.first().copied(),
                    Some(lid) => lane_ids
                        .iter()
                        .position(|&x| x == lid)
                        .and_then(|idx| lane_ids.get(idx + 1).copied()),
                };
                app.apply(Action::RackSetModulatorTriggerLane {
                    rack,
                    modulator,
                    lane: next_lane,
                })
            }
            Self::RemoveRackModulator { rack, modulator } => {
                app.apply(Action::RackRemoveModulator { rack, modulator })
            }
            Self::RemoveRackModLink { rack, link } => {
                app.apply(Action::RackRemoveModLink { rack, link })
            }
            Self::ToggleEffectBypass { device_id } => {
                app.apply(BypassTarget::Effect(device_id).toggle())
            }
            Self::OpenEffectDevice(device_id) => {
                if app.effect(device_id).is_some() {
                    app.open_effect(device_id)?;
                }
                Ok(Outcome::default())
            }
            Self::ToggleFocusedEffectBypass => {
                if let Detail::Effect(device) = app.detail() {
                    return app.apply(BypassTarget::Effect(device).toggle());
                }
                if let Detail::Rack(rack) = app.detail() {
                    if let RackChainFocus::Effect(device) = app.rack_chain_focus(rack) {
                        return app.apply(BypassTarget::Effect(device).toggle());
                    }
                }
                if app.mixer_canvas_focused() {
                    app.clamp_mixer_slot();
                    if let MixerSlot::Insert(idx) = app.mixer_ui().slot() {
                        if let Some(device) = app.mixer_focused_insert(idx) {
                            return app.apply(BypassTarget::Effect(device).toggle());
                        }
                    }
                }
                Ok(Outcome::default())
            }
        }
    }
}
