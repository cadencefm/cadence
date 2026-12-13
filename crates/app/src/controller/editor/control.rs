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

/// Narrow outcome of adjusting or resetting a control row.
pub(in crate::controller) enum ControlAdjustOutcome {
    Done,
    Message(String),
    Hand(HandGesture),
    Author(Box<SongOp>),
    Live(LiveOp),
    ToggleBypass(BypassTarget),
    ToggleMix(MixTarget, MixFlag),
    ZoneEdit(Id, u16, crate::zones::ZoneEdit),
    Select(SelectionEdit),
}

/// Narrow outcome of opening/activating a control row.
pub(in crate::controller) enum ControlOpenOutcome {
    Done,
    Message(String),
    Prompt(value_editor::ValuePrompt),
    OpenParameter(ParamRef),
    Browse(browser::BrowserTarget),
    Adjust(ControlAdjustOutcome),
    OpenNode(Id),
    OpenMacro { index: u8, binding: usize },
    OpenEffect(Id),
    EditDuck(Id),
    BrowseFilterGrooves(Id),
    RenameZone { rack: Id, zone: u16 },
}

/// Narrow outcome of moving an effect up or down in its rack chain.
pub(in crate::controller) enum ReorderOutcome {
    Edge(&'static str),
    Move(RackOp),
}

impl ControlTarget {
    pub(in crate::controller) fn adjust(
        &self,
        document: &Document,
        change: Adjustment,
    ) -> Result<ControlAdjustOutcome> {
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
        let toggle = |target: BypassTarget, reset: SongOp| {
            if nudge.is_some() {
                ControlAdjustOutcome::ToggleBypass(target)
            } else {
                ControlAdjustOutcome::Author(Box::new(reset))
            }
        };
        let out = match *self {
            Self::Param(address) => ControlAdjustOutcome::Hand(match nudge {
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
                MaterialEdit::SetNodeBypass {
                    node: stage,
                    bypassed: false,
                }
                .into(),
            ),
            Self::Effect(device) | Self::Bypass(device) => toggle(
                BypassTarget::Effect(device),
                RackOp::SetEffectBypass {
                    device,
                    bypassed: false,
                }
                .into(),
            ),
            Self::Mute(rack) => {
                if nudge.is_some() {
                    ControlAdjustOutcome::ToggleMix(MixTarget::Rack(rack), MixFlag::Mute)
                } else {
                    ControlAdjustOutcome::Live(LiveOp::set_rack_muted(rack, false))
                }
            }
            Self::Solo(rack) => {
                if nudge.is_some() {
                    ControlAdjustOutcome::ToggleMix(MixTarget::Rack(rack), MixFlag::Solo)
                } else {
                    ControlAdjustOutcome::Live(LiveOp::set_rack_solo(rack, false))
                }
            }
            Self::FilterEnvSource(device) => {
                let node = if let Some(direction) = direction {
                    let cadence_core::mixer::EffectKind::Filter(filter) =
                        &project.device(device).context("Effect missing")?.1.kind
                    else {
                        return Ok(ControlAdjustOutcome::Done);
                    };
                    let choices = std::iter::once(None)
                        .chain(document.filter_env_node_candidates().into_iter().map(Some))
                        .collect::<Vec<_>>();
                    let Some(next) = cycle(&choices, filter.env_node_id, direction) else {
                        return Ok(ControlAdjustOutcome::Done);
                    };
                    next
                } else {
                    None
                };
                ControlAdjustOutcome::Author(Box::new(
                    RackOp::SetFilterEnvSource { device, node }.into(),
                ))
            }
            Self::RackOutput(rack) => {
                let output = if let Some(direction) = direction {
                    let current = project.rack(rack).context("Rack missing")?.out().output();
                    let targets = cadence_core::mixer::valid_output_targets(&project.racks, rack);
                    let Some(next) = cycle(&targets, current, direction) else {
                        return Ok(ControlAdjustOutcome::Done);
                    };
                    next
                } else {
                    RackRef::Master
                };
                ControlAdjustOutcome::Author(Box::new(
                    RackOp::SetRackOutput { rack, output }.into(),
                ))
            }
            Self::Zone { rack, zone, field } => {
                let current = project
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .context("Zone missing")?;
                let Some(value) = field.adjustment(current, change) else {
                    return Ok(ControlAdjustOutcome::Done);
                };
                ControlAdjustOutcome::ZoneEdit(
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
                    return Ok(ControlAdjustOutcome::Done);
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
                    return Ok(ControlAdjustOutcome::Done);
                };
                let position = project.rack_chain(rack).context("Rack missing")?.len();
                ControlAdjustOutcome::Author(Box::new(
                    RackOp::MoveEffect {
                        device,
                        rack,
                        position,
                    }
                    .into(),
                ))
            }
            Self::EffectSlot(device) => {
                let Some(direction) = direction else {
                    return Ok(ControlAdjustOutcome::Done);
                };
                return Ok(
                    match reorder_effect(project, device, isize::from(direction.signum()))? {
                        ReorderOutcome::Edge(msg) => ControlAdjustOutcome::Message(msg.into()),
                        ReorderOutcome::Move(op) => {
                            ControlAdjustOutcome::Author(Box::new(op.into()))
                        }
                    },
                );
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
                ControlAdjustOutcome::Select(SelectionEdit::DuckField { id, field, edit })
            }
            Self::Duck { field: None, .. }
            | Self::MacroBinding { .. }
            | Self::SamplerSource { .. }
            | Self::ModulationLink { .. }
            | Self::Text => ControlAdjustOutcome::Done,
        };
        Ok(out)
    }
}

pub(in crate::controller) fn reorder_effect(
    project: &Project,
    device: Id,
    delta: isize,
) -> Result<ReorderOutcome> {
    let (rack, _) = project.device(device).context("Effect missing")?;
    let chain = project.rack_chain(rack).context("Rack missing")?;
    let current = chain
        .iter()
        .position(|d| d.id == device)
        .context("Effect not in chain")?;
    let position = current.saturating_add_signed(delta).min(chain.len() - 1);
    if position == current {
        return Ok(ReorderOutcome::Edge(if delta < 0 {
            "Effect is already first in chain"
        } else {
            "Effect is already last in chain"
        }));
    }
    Ok(ReorderOutcome::Move(RackOp::MoveEffect {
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
    ) -> Result<ControlOpenOutcome> {
        let document = playback.document();
        let fields = value_editor::Fields::new(playback, self.workspace(), assets);
        use ControlTarget::*;
        Ok(match target {
            ModulationLink { node, .. } | ControlStage { curve: node, .. } => {
                ControlOpenOutcome::OpenNode(node)
            }
            MacroBinding { index, binding } => ControlOpenOutcome::OpenMacro { index, binding },
            Effect(id) => ControlOpenOutcome::OpenEffect(id),
            EffectRack(id) => {
                ControlOpenOutcome::Message(self.open_move_effect_rack_picker(document, id)?)
            }
            Duck { id, field: None } => ControlOpenOutcome::EditDuck(id),
            Duck {
                id,
                field: Some(field),
            } => ControlOpenOutcome::Prompt(fields.begin_duck_value_input(id, field)?),
            SamplerSource { rack, zone, module } => {
                ControlOpenOutcome::Browse(browser::BrowserTarget::AssignModule {
                    rack,
                    zone_id: zone,
                    module_id: Some(module),
                })
            }
            Param(ParamRef::Effect {
                device,
                param: EffectParam::EnvPattern,
            }) => ControlOpenOutcome::BrowseFilterGrooves(device),
            Param(address) => ControlOpenOutcome::OpenParameter(address),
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
                    .modules()
                    .iter()
                    .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    .map(|m| m.id);
                ControlOpenOutcome::Browse(browser::BrowserTarget::AssignModule {
                    rack,
                    zone_id: zone.id(),
                    module_id,
                })
            }
            Zone {
                rack,
                zone,
                field: ZoneControl::Name,
            } => ControlOpenOutcome::RenameZone { rack, zone },
            Zone { rack, zone, field } => ControlOpenOutcome::Prompt(
                fields.begin_zone_field_value_input(rack, zone, field, String::new())?,
            ),
            RackOutput(id) => {
                ControlOpenOutcome::Message(self.open_graph_route_rack_picker(document, id)?)
            }
            FilterEnvSource(id) => {
                ControlOpenOutcome::Message(self.open_filter_env_source_picker(document, id)?)
            }
            Mute(_) | Solo(_) | Bypass(_) => ControlOpenOutcome::Adjust(target.adjust(
                document,
                Adjustment::Nudge {
                    direction: 1,
                    coarse: false,
                    repeat: false,
                },
            )?),
            Text | EffectSlot(_) => ControlOpenOutcome::Done,
        })
    }
}
