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
    pub(super) fn resolve(
        self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        assets: &AssetCatalogs,
        rack: Id,
        zone: u16,
    ) -> Result<Reply> {
        let project = document.project();
        let patch = project.voice_patch(rack).context("Voice Rack missing")?;
        let active = patch.zone(zone).context("Zone missing")?;
        let patchbay = |w: &crate::workspace::Workspace| {
            w.patchbay_status(project, rack)
                .map_or(Reply::Done, Reply::Message)
        };
        Ok(match self {
            Self::SelectRackTab(tab) => Reply::command(StudioCommand::SetRackTab(tab)),
            Self::SelectRackModule(slot) | Self::BrowseRackModule(slot) => {
                if slot > active.modules.len() {
                    return Ok(Reply::Done);
                }
                workspace.select_panel_slot(project, rack, slot);
                if matches!(self, Self::BrowseRackModule(_)) {
                    Reply::command(StudioCommand::BrowseSamples)
                } else {
                    Reply::Done
                }
            }
            Self::InspectZone(index) => {
                workspace.select_zone(
                    project,
                    rack,
                    crate::workspace::ZoneChoice::Inspect(index),
                    None,
                );
                Reply::Done
            }
            Self::SelectRackZone(index) | Self::SelectRackKitZone(index) => {
                let Some(z) = patch.zones.get(index) else {
                    return Ok(Reply::Done);
                };
                let tab = matches!(self, Self::SelectRackKitZone(_)).then_some(RackTab::Panel);
                workspace.select_zone(project, rack, crate::workspace::ZoneChoice::Id(z.id), tab);
                workspace
                    .zone_status(project, rack)
                    .map_or(Reply::Done, Reply::Message)
            }
            Self::ToggleRackModuleBypass { module_id } => {
                Reply::Command(Command::ToggleBypass(BypassTarget::Module {
                    rack,
                    zone,
                    module: module_id,
                }))
            }
            Self::ToggleRackZoneMuted { zone_index } | Self::ToggleRackZoneSolo { zone_index } => {
                let Some(z) = patch.zones.get(zone_index) else {
                    return Ok(Reply::Done);
                };
                let flag = if matches!(self, Self::ToggleRackZoneMuted { .. }) {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                Reply::Command(MixTarget::Zone { rack, zone: z.id }.toggle(flag))
            }
            Self::ToggleRackKitGrid => {
                workspace
                    .toggle_kit_grid(project)
                    .map_or(Reply::Done, |show| {
                        Reply::Message(
                            if show {
                                "Kit Zone Grid · click any voice to inspect its circuit"
                            } else {
                                "Rack Macro Circuit"
                            }
                            .into(),
                        )
                    })
            }
            Self::OpenRackSampleDeck { module_id } => {
                let key = module_sample_key(rack, zone, module_id);
                Reply::Visit(crate::workspace::Visit::Sample {
                    key,
                    frames: assets.resolved().sample(key).map_or(0, |s| s.frames),
                })
            }
            Self::SetRackStripScroll(first) => {
                workspace.set_rack_strip(project, first);
                Reply::Done
            }
            Self::SelectRackCable(id) => {
                if !workspace.select_patchbay_cable(project, rack, zone, id) {
                    return Ok(Reply::Done);
                }
                patchbay(workspace)
            }
            Self::SelectPatchbayNode { col, row, open } => {
                let Some(module) = workspace.select_patchbay_node(project, rack, col, row) else {
                    return Ok(Reply::Done);
                };
                if open {
                    workspace
                        .focus_panel_module(project, rack, module)
                        .map_or(Reply::Done, |name| {
                            Reply::Message(format!("Panel · {name}"))
                        })
                } else {
                    patchbay(workspace)
                }
            }
            Self::ConnectRackCable {
                from_module,
                to_module,
                to_port_index,
            } => Self::connect_rack_cable(active, rack, from_module, to_module, to_port_index)?,
            Self::DisconnectRackCable { cable_id } => Reply::command(Action::RackDisconnectCable {
                rack,
                zone,
                cable: cable_id,
            }),
        })
    }

    fn connect_rack_cable(
        zone: &RackZone,
        rack_id: Id,
        from_module: u16,
        to_module: u16,
        to_port_index: Option<u8>,
    ) -> Result<Reply> {
        ensure!(from_module != to_module, "Cannot patch a module to itself");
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
        Ok(Reply::command(Action::RackConnectCable {
            rack: rack_id,
            zone: zone.id,
            from_module,
            to_module,
            to_port,
            amount,
        }))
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
    pub(in crate::controller::editor) fn resolve(
        self,
        project: &Project,
        workspace: &mut crate::workspace::Workspace,
    ) -> Result<Reply> {
        Ok(match self {
            Self::FocusRackChain { rack, focus } => {
                if !workspace.select_rack_chain_stage(project, rack, focus) {
                    return Ok(Reply::Done);
                }
                workspace.select_rack(rack);
                let owner = project.rack_ref(rack).context("Rack missing")?;
                let label = match focus {
                    RackChainFocus::Overview => "Chain Overview",
                    RackChainFocus::Out => "Out Strip",
                    RackChainFocus::Effect(id) => project
                        .device(id)
                        .context("Effect missing")?
                        .1
                        .name
                        .as_str(),
                    RackChainFocus::Modulator(id) => owner
                        .modulator(id)
                        .context("Modulator missing")?
                        .name
                        .as_str(),
                };
                Reply::Message(format!("{} · {label}", owner.name))
            }
            Self::ToggleRackModulatorBypass { rack, modulator } => {
                Reply::Command(Command::ToggleBypass(BypassTarget::RackMod {
                    rack,
                    modulator,
                }))
            }
            Self::CycleRackModulatorTriggerLane { rack, modulator } => {
                let Some(current) = project.rack_ref(rack).and_then(|r| r.modulator(modulator))
                else {
                    return Ok(Reply::Done);
                };
                let mut lanes = project.lanes.iter();
                if let Some(id) = current.trigger_lane {
                    lanes.find(|l| l.id == id);
                }
                Reply::command(Action::RackSetModulatorTriggerLane {
                    rack,
                    modulator,
                    lane: lanes.next().map(|l| l.id),
                })
            }
            Self::RemoveRackModulator { rack, modulator } => {
                Reply::command(Action::RackRemoveModulator { rack, modulator })
            }
            Self::RemoveRackModLink { rack, link } => {
                Reply::command(Action::RackRemoveModLink { rack, link })
            }
            Self::ToggleEffectBypass { device_id } => {
                Reply::Command(Command::ToggleBypass(BypassTarget::Effect(device_id)))
            }
            Self::OpenEffectDevice(id) => Reply::command(StudioCommand::OpenEffect(id)),
            Self::ToggleFocusedEffectBypass => {
                workspace.focused_effect(project).map_or(Reply::Done, |id| {
                    Reply::Command(Command::ToggleBypass(BypassTarget::Effect(id)))
                })
            }
        })
    }
}
