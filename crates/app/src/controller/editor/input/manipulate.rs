//! Control targeting shared by the mixer, bus controls and voice racks.
use super::*;
use crate::commands::{NormalScope, TargetVerb};
use crate::controller::dispatch::SelectionEdit;
use crate::live_session::MixFlag;
use crate::pointer::HoveredEntity;
use cadence_core::mixer::EffectKind;

/// Narrow mute/solo or bypass switch action targeted by hover or workspace scope.
pub(in crate::controller) enum SwitchAction {
    ToggleMix(MixTarget, MixFlag),
    ToggleBypass(BypassTarget),
}

impl HoveredEntity {
    pub(in crate::controller) fn rename_target(
        &self,
        project: &Project,
        w: &workspace::Workspace,
    ) -> Option<EntityRef> {
        Some(match *self {
            Self::ArrangeLane { lane_id } => EntityRef::Lane(lane_id),
            Self::ArrangeSection { instance_id } => {
                EntityRef::Section(project.instance(instance_id)?.section)
            }
            Self::RackZone {
                rack_id, zone_id, ..
            } => EntityRef::Zone {
                rack: rack_id,
                zone: zone_id,
            },
            Self::RackModule {
                rack_id,
                zone_id,
                module_id,
                ..
            } => EntityRef::Module {
                rack: rack_id,
                zone: zone_id,
                module: module_id,
            },
            Self::Effect { device_id, .. } => EntityRef::Effect(device_id),
            Self::MacroSlot { index, .. } => EntityRef::Macro(index),
            Self::PatternSource { node_id } => EntityRef::Node(node_id),
            Self::BankMaterial { index } => {
                EntityRef::Node(w.bank().query().visible_nodes(project).nth(index)?.id)
            }
            _ => return None,
        })
    }

    pub(in crate::controller) fn switch(&self, flag: MixFlag) -> Option<SwitchAction> {
        let mute = flag == MixFlag::Mute;
        Some(match *self {
            Self::Effect { device_id, .. } if mute => {
                SwitchAction::ToggleBypass(BypassTarget::Effect(device_id))
            }
            Self::RackModule {
                rack_id,
                zone_id,
                module_id,
                ..
            } if mute => SwitchAction::ToggleBypass(BypassTarget::Module {
                rack: rack_id,
                zone: zone_id,
                module: module_id,
            }),
            Self::RackModule { rack_id, .. } => {
                SwitchAction::ToggleMix(MixTarget::Rack(RackRef::Rack(rack_id)), flag)
            }
            Self::RackZone {
                rack_id, zone_id, ..
            } => SwitchAction::ToggleMix(
                MixTarget::Zone {
                    rack: rack_id,
                    zone: zone_id,
                },
                flag,
            ),
            _ => return None,
        })
    }
}

impl workspace::Workspace {
    pub(in crate::controller) fn detail_rack_for_action(&self) -> RackRef {
        match self.detail() {
            Detail::Rack(rack) if self.focused_deck_kind() == Some(DeckKind::Rack) => rack,
            _ => self.selection().rack(),
        }
    }

    pub(in crate::controller) fn switch(
        &self,
        project: &Project,
        scope: NormalScope,
        flag: MixFlag,
        row: Option<ControlTarget>,
    ) -> Option<SwitchAction> {
        use NormalScope::*;
        let mute = flag == MixFlag::Mute;
        Some(match scope {
            ArrangePlacements | ArrangeEvaluated | Orbit => {
                SwitchAction::ToggleMix(MixTarget::Lane(self.selection().lane()?), flag)
            }
            DetailEffect | DetailFilterEffect if mute => {
                SwitchAction::ToggleBypass(BypassTarget::Effect(self.focused_effect(project)?))
            }
            DetailRackBus | Mixer => {
                if let (MixFlag::Mute, Some(ControlTarget::Effect(id))) = (flag, row) {
                    return Some(SwitchAction::ToggleBypass(BypassTarget::Effect(id)));
                }
                SwitchAction::ToggleMix(MixTarget::Rack(self.detail_rack_for_action()), flag)
            }
            PatternDerived | GraphComposition if mute => {
                let node = project.node(self.selection().node()?)?;
                if !matches!(node.body, NodeBody::Apply { .. }) {
                    return None;
                }
                SwitchAction::ToggleBypass(BypassTarget::Node(node.id))
            }
            DetailRackPanel | DetailRackPatchbay | DetailRackZones => {
                let RackRef::Rack(rack) = self.detail_rack_for_action() else {
                    return None;
                };
                let strip = SwitchAction::ToggleMix(MixTarget::Rack(RackRef::Rack(rack)), flag);
                let ui = self.rack_ui_for_rack(rack);
                if mute && ui.tab == RackTab::Panel {
                    match row {
                        Some(ControlTarget::Effect(id)) => {
                            return Some(SwitchAction::ToggleBypass(BypassTarget::Effect(id)))
                        }
                        Some(
                            ControlTarget::Mute(_)
                            | ControlTarget::Solo(_)
                            | ControlTarget::RackOutput(_)
                            | ControlTarget::Duck { .. }
                            | ControlTarget::Param(ParamRef::Out { .. } | ParamRef::Send { .. }),
                        ) => return Some(strip),
                        _ => {}
                    }
                }
                let Some(zone) = self.active_rack_zone(project, rack) else {
                    return Some(strip);
                };
                if ui.tab == RackTab::Zones || ui.kit_grid {
                    SwitchAction::ToggleMix(
                        MixTarget::Zone {
                            rack,
                            zone: zone.id(),
                        },
                        flag,
                    )
                } else if let Some(module) = ui.focused_module(zone).filter(|_| mute) {
                    SwitchAction::ToggleBypass(BypassTarget::Module {
                        rack,
                        zone: zone.id(),
                        module,
                    })
                } else {
                    strip
                }
            }
            _ => SwitchAction::ToggleMix(MixTarget::Rack(self.active_track_rack(project)?), flag),
        })
    }

    pub(in crate::controller) fn delete_value_at(
        &self,
        project: &Project,
        node: Id,
        step: usize,
    ) -> Result<Option<MaterialEdit>> {
        let point = self
            .value_cursor_at(project, node, step)
            .context("Open a literal value source")?;
        if !point.authored {
            return Ok(None);
        }
        ensure!(
            point.deletable(),
            "A value curve needs one point; edit its value instead of deleting the last point"
        );
        Ok(Some(MaterialEdit::SetValue {
            node: point.node,
            step: point.offset as u32,
            value: None,
        }))
    }

    pub(in crate::controller) fn rename_mix_target(
        &self,
        row: Option<ControlTarget>,
    ) -> MixRenameTarget {
        let rack = self.detail_rack_for_action();
        let entity = match row {
            Some(ControlTarget::Effect(id)) => EntityRef::Effect(id),
            Some(ControlTarget::Duck { id, .. }) => return MixRenameTarget::EditDuck(id),
            _ => match self.rack_chain_focus(rack) {
                RackChainFocus::Modulator(modulator) if !self.mixer_canvas_focused() => {
                    EntityRef::RackMod { rack, modulator }
                }
                _ => EntityRef::Rack(rack),
            },
        };
        MixRenameTarget::Entity(entity)
    }
}

/// Narrow target resolved when renaming a focused mixer/bus strip item.
pub(in crate::controller) enum MixRenameTarget {
    Entity(EntityRef),
    EditDuck(Id),
}

/// Narrow outcome of unlinking a focused control row.
pub(in crate::controller) enum UnlinkOutcome {
    Author(Box<SongOp>),
    Message(&'static str),
}

/// Narrow outcome of resetting a focused mixer target.
pub(in crate::controller) enum MixResetOutcome {
    Done,
    Author(RackOp),
    ResetParam(ParamRef),
    Select(SelectionEdit),
}

/// Narrow outcome of a target verb on the Sample deck.
pub(in crate::controller) enum SampleVerbOutcome {
    Done,
    Sample(sample_deck::SampleOutcome),
    Input(value_editor::SampleInputStart),
}

impl ControlTarget {
    pub(in crate::controller) fn unlink(&self, doc: &Document) -> Option<UnlinkOutcome> {
        Some(match *self {
            Self::ModulationLink { id, .. } => UnlinkOutcome::Author(Box::new(
                ParamOp::DeleteModulation { modulation: id }.into(),
            )),
            Self::ControlStage { stage, .. } => UnlinkOutcome::Author(Box::new(
                MaterialEdit::Unwrap {
                    site: doc.sole_reader_site(stage).ok()?,
                    stage,
                }
                .into(),
            )),
            Self::MacroBinding { index, binding } => UnlinkOutcome::Author(Box::new(
                ParamOp::UnbindMacro {
                    index,
                    binding: Some(binding),
                }
                .into(),
            )),
            Self::FilterEnvSource(device) => {
                if doc.project().device(device).is_some_and(
                    |(_, d)| matches!(d.kind, EffectKind::Filter(fp) if fp.env_node_id.is_some()),
                ) {
                    UnlinkOutcome::Author(Box::new(
                        RackOp::SetFilterEnvSource { device, node: None }.into(),
                    ))
                } else {
                    UnlinkOutcome::Message(
                        "Filter already uses the Groove Bank · choose a node to replace it",
                    )
                }
            }
            _ => return None,
        })
    }
    pub(in crate::controller) fn remove_mix_target(
        row: Option<Self>,
    ) -> Result<RackOp, &'static str> {
        match row {
            Some(Self::Effect(device)) => Ok(RackOp::DeleteEffect { device }),
            Some(Self::Param(ParamRef::Send {
                rack: RackRef::Rack(rack),
                target,
            })) => Ok(RackOp::SetRackSend {
                rack,
                target,
                amount: None,
            }),
            Some(Self::Duck { id, .. }) => Ok(RackOp::DeleteDuck { duck: id }),
            _ => Err("Select an insert, send or duck to remove it"),
        }
    }
    pub(in crate::controller) fn reset_mix_target(row: Option<Self>) -> MixResetOutcome {
        match row {
            Some(Self::Effect(device)) => MixResetOutcome::Author(RackOp::SetEffectBypass {
                device,
                bypassed: false,
            }),
            Some(Self::Param(addr)) => MixResetOutcome::ResetParam(addr),
            Some(Self::RackOutput(rack)) => MixResetOutcome::Author(RackOp::SetRackOutput {
                rack,
                output: RackRef::Master,
            }),
            Some(Self::Duck { id, .. }) => MixResetOutcome::Select(SelectionEdit::DuckField {
                id,
                field: DuckField::Depth,
                edit: crate::controls::DuckEdit::Reset,
            }),
            _ => MixResetOutcome::Done,
        }
    }
}

impl TargetVerb {
    pub(in crate::controller) fn sample(
        self,
        playback: &Playback,
        w: &workspace::Workspace,
        assets: &AssetCatalogs,
    ) -> Result<SampleVerbOutcome> {
        use crate::state::SampleToolbarField;
        use sample_deck::{SampleCommand, SampleEdit, SampleOutcome, SliceEdit};
        use TargetVerb::*;
        let doc = playback.document();
        let Some((rack, zone, module)) = w.resolve_sample_deck_target(doc.project()) else {
            return Ok(SampleVerbOutcome::Done);
        };
        let key = module_sample_key(rack, zone, module);
        let field = w.sample().toolbar_field();
        let marker = || {
            w.active_sample_marker(
                Parameters::for_edit(playback, assets, w.arrange().step),
                key,
            )
        };
        Ok(match self {
            AuditionTarget => {
                SampleVerbOutcome::Sample(SampleOutcome::Command(key, SampleCommand::Audition))
            }
            ComposeOrCreate => SampleVerbOutcome::Sample(SampleOutcome::SampleEdit(
                SampleEdit::Slices(key, SliceEdit::Split),
            )),
            DeleteOrClear => SampleVerbOutcome::Sample(SampleOutcome::SampleEdit(
                SampleEdit::Slices(key, SliceEdit::Remove),
            )),
            DeleteContainer => {
                SampleVerbOutcome::Sample(SampleOutcome::Command(key, SampleCommand::ClearSlices))
            }
            ResetDefault => SampleVerbOutcome::Sample(
                sample_deck::SampleLens::new(doc, w, assets, key)?.reset(),
            ),
            RenameOrProperties => SampleVerbOutcome::Sample(SampleOutcome::Command(
                key,
                SampleCommand::RenameSlice(marker().context("No slice at the cursor")?),
            )),
            ActivateOrOpen if assets.resolved().sample(key).is_none() => {
                SampleVerbOutcome::Sample(SampleOutcome::Browse(sample_deck::assign_sample(key)))
            }
            ActivateOrOpen if field == SampleToolbarField::SnapZero => {
                SampleVerbOutcome::Sample(SampleOutcome::SampleSetting(
                    workspace::SampleSetting::SnapZero(!w.sample().snap_zero()),
                ))
            }
            ActivateOrOpen if field == SampleToolbarField::Cursor => {
                SampleVerbOutcome::Sample(SampleOutcome::Command(
                    key,
                    marker().map_or(SampleCommand::Audition, SampleCommand::RenameSlice),
                ))
            }
            ActivateOrOpen | ExactValueEntry => SampleVerbOutcome::Input(
                value_editor::Fields::new(playback, w, assets)
                    .begin_sample_toolbar_value_input(field)?,
            ),
            _ => SampleVerbOutcome::Done,
        })
    }
}
