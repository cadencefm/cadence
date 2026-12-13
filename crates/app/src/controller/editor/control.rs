//! Control rows resolve to typed operations. Only a parameter gesture can move a live ride.
use super::*;
use crate::controls::{Adjustment, DuckEdit};

fn cycle<T: Copy + PartialEq>(items: &[T], current: T, direction: i8) -> Option<T> {
    if items.len() < 2 || direction == 0 {
        return None;
    }
    let at = items.iter().position(|&item| item == current)?;
    let next = (at as isize + isize::from(direction.signum())).rem_euclid(items.len() as isize);
    items.get(next as usize).copied()
}

impl ControlTarget {
    pub(in crate::controller) fn adjust(
        &self,
        document: &Document,
        change: Adjustment,
    ) -> Result<Reply> {
        let project = document.project();
        let nudge = match change {
            Adjustment::Reset => None,
            Adjustment::Nudge {
                direction,
                coarse,
                repeat,
            } => Some((direction, coarse, repeat)),
        };
        let direction = nudge.map(|(d, _, _)| d);
        let toggle = |target: BypassTarget, reset: Action| {
            if nudge.is_some() {
                Reply::Command(Command::ToggleBypass(target))
            } else {
                Reply::command(reset)
            }
        };
        let reply = match *self {
            Self::Param(address) => Reply::command(match nudge {
                Some((direction, coarse, repeat)) => HandGesture::Nudge {
                    address,
                    direction,
                    coarse,
                    repeat,
                },
                None => HandGesture::Reset(address),
            }),
            Self::ControlStage { stage, .. } => toggle(
                BypassTarget::Node(stage),
                Action::SetNodeBypass {
                    node: stage,
                    bypassed: false,
                },
            ),
            Self::Effect(device) | Self::Bypass(device) => toggle(
                BypassTarget::Effect(device),
                Action::SetEffectBypass {
                    device,
                    bypassed: false,
                },
            ),
            Self::Mute(rack) => {
                if nudge.is_some() {
                    Reply::Command(Command::ToggleMute(MixTarget::Rack(rack)))
                } else {
                    Reply::command(Action::SetRackMuted { rack, muted: false })
                }
            }
            Self::Solo(rack) => {
                if nudge.is_some() {
                    Reply::Command(Command::ToggleSolo(MixTarget::Rack(rack)))
                } else {
                    Reply::command(Action::SetRackSolo { rack, solo: false })
                }
            }
            Self::FilterEnvSource(device) => {
                let node = if let Some(direction) = direction {
                    let cadence_core::mixer::EffectKind::Filter(filter) =
                        &project.device(device).context("Effect missing")?.1.kind
                    else {
                        return Ok(Reply::Done);
                    };
                    let choices = std::iter::once(None)
                        .chain(document.filter_env_node_candidates().into_iter().map(Some))
                        .collect::<Vec<_>>();
                    let Some(next) = cycle(&choices, filter.env_node_id, direction) else {
                        return Ok(Reply::Done);
                    };
                    next
                } else {
                    None
                };
                Reply::command(Action::SetFilterEnvSource { device, node })
            }
            Self::RackOutput(rack) => {
                let output = if let Some(direction) = direction {
                    let current = project.rack(rack).context("Rack missing")?.out.output;
                    let targets = cadence_core::mixer::valid_output_targets(&project.racks, rack);
                    let Some(next) = cycle(&targets, current, direction) else {
                        return Ok(Reply::Done);
                    };
                    next
                } else {
                    RackRef::Master
                };
                Reply::command(Action::SetRackOutput { rack, output })
            }
            Self::Zone { rack, zone, field } => {
                let current = project
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .context("Zone missing")?;
                let Some(value) = field.adjustment(current, change) else {
                    return Ok(Reply::Done);
                };
                Reply::ZoneEdit(
                    rack,
                    zone,
                    crate::zones::ZoneEdit::Field {
                        value,
                        repeat: nudge.map(|(_, _, repeat)| repeat),
                    },
                )
            }
            Self::EffectRack(device) => {
                let Some(direction) = direction else {
                    return Ok(Reply::Done);
                };
                let (owner, _) = project.device(device).context("Effect missing")?;
                let racks = workspace::mixer::strips(project)
                    .filter(|rack| {
                        rack.rack_ref() == owner
                            || rack.chain.len() < cadence_core::mixer::MAX_CHAIN_EFFECTS
                    })
                    .map(|rack| rack.rack_ref())
                    .collect::<Vec<_>>();
                let Some(rack) = cycle(&racks, owner, direction) else {
                    return Ok(Reply::Done);
                };
                let position = project.rack_chain(rack).context("Rack missing")?.len();
                Reply::command(Action::MoveEffect {
                    device,
                    rack,
                    position,
                })
            }
            Self::EffectSlot(device) => {
                let Some(direction) = direction else {
                    return Ok(Reply::Done);
                };
                return reorder_effect(project, device, isize::from(direction.signum()));
            }
            Self::Duck {
                id,
                field: Some(field),
            } => {
                let edit = match nudge {
                    Some((direction, coarse, coalesce)) => DuckEdit::Nudge {
                        direction,
                        coarse,
                        coalesce,
                    },
                    None => DuckEdit::Reset,
                };
                Reply::Select(SelectionEdit::DuckField { id, field, edit })
            }
            Self::Duck { field: None, .. }
            | Self::MacroBinding { .. }
            | Self::SamplerSource { .. }
            | Self::ModulationLink { .. }
            | Self::Text => Reply::Done,
        };
        Ok(reply)
    }
}

pub(in crate::controller) fn reorder_effect(
    project: &Project,
    device: Id,
    delta: isize,
) -> Result<Reply> {
    let (rack, _) = project.device(device).context("Effect missing")?;
    let chain = project.rack_chain(rack).context("Rack missing")?;
    let current = chain
        .iter()
        .position(|d| d.id == device)
        .context("Effect not in chain")?;
    let position = current.saturating_add_signed(delta).min(chain.len() - 1);
    if position == current {
        return Ok(Reply::Message(
            if delta < 0 {
                "Effect is already first in chain"
            } else {
                "Effect is already last in chain"
            }
            .into(),
        ));
    }
    Ok(Reply::command(Action::MoveEffect {
        device,
        rack,
        position,
    }))
}

impl crate::Editor {
    pub(super) fn open_control_target(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        target: ControlTarget,
    ) -> Result<Reply> {
        let document = playback.document();
        let fields = value_editor::Fields::new(playback, self.workspace(), assets);
        use ControlTarget::*;
        let command = match target {
            ModulationLink { node, .. } | ControlStage { curve: node, .. } => {
                StudioCommand::OpenNode(node)
            }
            MacroBinding { index, binding } => StudioCommand::OpenMacro {
                index,
                binding: Some(binding),
            },
            Effect(id) => StudioCommand::OpenEffect(id),
            EffectRack(id) => return self.open_move_effect_rack_picker(document, id),
            Duck { id, field: None } => StudioCommand::Workflow(WorkflowKind::EditDuck(id)),
            Duck {
                id,
                field: Some(field),
            } => return fields.begin_duck_value_input(id, field),
            SamplerSource { rack, zone, module } => {
                return Ok(Reply::Browse(browser::BrowserTarget::AssignModule {
                    rack,
                    zone_id: zone,
                    module_id: Some(module),
                }))
            }
            Param(ParamRef::Effect {
                device,
                param: EffectParam::EnvPattern,
            }) => StudioCommand::BrowseFilterGrooves(Some(device)),
            Param(address) => return Ok(Reply::OpenParameter(address)),
            Zone {
                rack,
                zone,
                field: ZoneControl::SamplePath,
            } => {
                let zone = document
                    .project()
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .context("Zone missing")?;
                let module_id = zone
                    .modules
                    .iter()
                    .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    .map(|m| m.id);
                return Ok(Reply::Browse(browser::BrowserTarget::AssignModule {
                    rack,
                    zone_id: zone.id,
                    module_id,
                }));
            }
            Zone {
                rack,
                zone,
                field: ZoneControl::Name,
            } => StudioCommand::RenameEntity(EntityRef::Zone { rack, zone }),
            Zone { rack, zone, field } => {
                return fields.begin_zone_field_value_input(rack, zone, field, String::new())
            }
            RackOutput(id) => return self.open_graph_route_rack_picker(document, id),
            FilterEnvSource(id) => return self.open_filter_env_source_picker(document, id),
            Mute(_) | Solo(_) | Bypass(_) => {
                return target.adjust(
                    document,
                    Adjustment::Nudge {
                        direction: 1,
                        coarse: false,
                        repeat: false,
                    },
                )
            }
            Text | EffectSlot(_) => return Ok(Reply::Done),
        };
        Ok(Reply::command(command))
    }
}
