//! Control targeting shared by the mixer, bus controls and voice racks.
use super::*;
use crate::commands::{NormalScope, TargetVerb};
use crate::controller::dispatch::SelectionEdit;
use crate::live_session::MixFlag;
use crate::pointer::HoveredEntity;
use cadence_core::mixer::EffectKind;

impl HoveredEntity {
    pub(super) fn rename_target(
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

    pub(super) fn switch(&self, flag: MixFlag) -> Option<Command> {
        let mute = flag == MixFlag::Mute;
        Some(match *self {
            Self::Effect { device_id, .. } if mute => {
                Command::ToggleBypass(BypassTarget::Effect(device_id))
            }
            Self::RackModule {
                rack_id,
                zone_id,
                module_id,
                ..
            } if mute => Command::ToggleBypass(BypassTarget::Module {
                rack: rack_id,
                zone: zone_id,
                module: module_id,
            }),
            Self::RackModule { rack_id, .. } => {
                MixTarget::Rack(RackRef::Rack(rack_id)).toggle(flag)
            }
            Self::RackZone {
                rack_id, zone_id, ..
            } => MixTarget::Zone {
                rack: rack_id,
                zone: zone_id,
            }
            .toggle(flag),
            _ => return None,
        })
    }
}

impl workspace::Workspace {
    pub(super) fn detail_rack_for_action(&self) -> RackRef {
        match self.detail() {
            Detail::Rack(rack) if self.focused_deck_kind() == Some(DeckKind::Rack) => rack,
            _ => self.selection().rack(),
        }
    }

    pub(super) fn switch(
        &self,
        project: &Project,
        scope: NormalScope,
        flag: MixFlag,
        row: Option<ControlTarget>,
    ) -> Option<Command> {
        use NormalScope::*;
        let mute = flag == MixFlag::Mute;
        Some(match scope {
            ArrangePlacements | ArrangeEvaluated | Orbit => {
                MixTarget::Lane(self.selection().lane()?).toggle(flag)
            }
            DetailEffect | DetailFilterEffect if mute => {
                Command::ToggleBypass(BypassTarget::Effect(self.focused_effect(project)?))
            }
            DetailRackBus | Mixer => {
                if let (MixFlag::Mute, Some(ControlTarget::Effect(id))) = (flag, row) {
                    return Some(Command::ToggleBypass(BypassTarget::Effect(id)));
                }
                MixTarget::Rack(self.detail_rack_for_action()).toggle(flag)
            }
            PatternDerived | GraphComposition if mute => {
                let node = project.node(self.selection().node()?)?;
                if !matches!(node.body, NodeBody::Apply { .. }) {
                    return None;
                }
                Command::ToggleBypass(BypassTarget::Node(node.id))
            }
            DetailRackPanel | DetailRackPatchbay | DetailRackZones => {
                let RackRef::Rack(rack) = self.detail_rack_for_action() else {
                    return None;
                };
                let strip = MixTarget::Rack(RackRef::Rack(rack)).toggle(flag);
                let ui = self.rack_ui_for_rack(rack);
                if mute && ui.tab == RackTab::Panel {
                    match row {
                        Some(ControlTarget::Effect(id)) => {
                            return Some(Command::ToggleBypass(BypassTarget::Effect(id)))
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
                    MixTarget::Zone {
                        rack,
                        zone: zone.id,
                    }
                    .toggle(flag)
                } else if let Some(module) = ui.focused_module(zone).filter(|_| mute) {
                    Command::ToggleBypass(BypassTarget::Module {
                        rack,
                        zone: zone.id,
                        module,
                    })
                } else {
                    strip
                }
            }
            _ => MixTarget::Rack(self.active_track_rack(project)?).toggle(flag),
        })
    }

    pub(in crate::controller) fn delete_value_at(
        &self,
        project: &Project,
        node: Id,
        step: usize,
    ) -> Result<Reply> {
        let point = self
            .value_cursor_at(project, node, step)
            .context("Open a literal value source")?;
        if !point.authored {
            return Ok(Reply::Message(
                "This is a held/interpolated value, not an authored point".into(),
            ));
        }
        ensure!(
            point.deletable(),
            "A value curve needs one point; edit its value instead of deleting the last point"
        );
        Ok(Reply::command(Action::SetValue {
            node: point.node,
            step: point.offset as u32,
            value: None,
        }))
    }

    pub(super) fn rename_mix_target(&self, row: Option<ControlTarget>) -> Result<Reply> {
        let rack = self.detail_rack_for_action();
        let entity = match row {
            Some(ControlTarget::Effect(id)) => EntityRef::Effect(id),
            Some(ControlTarget::Duck { id, .. }) => {
                return Ok(Reply::command(StudioCommand::Workflow(
                    WorkflowKind::EditDuck(id),
                )))
            }
            _ => match self.rack_chain_focus(rack) {
                RackChainFocus::Modulator(modulator) if !self.mixer_canvas_focused() => {
                    EntityRef::RackMod { rack, modulator }
                }
                _ => EntityRef::Rack(rack),
            },
        };
        Ok(Reply::command(StudioCommand::RenameEntity(entity)))
    }
}

impl ControlTarget {
    pub(super) fn unlink(self, doc: &Document) -> Option<Reply> {
        Some(match self {
            Self::ModulationLink { id, .. } => {
                Reply::command(Action::DeleteModulation { modulation: id })
            }
            Self::ControlStage { stage, .. } => Reply::command(Action::Unwrap {
                site: doc.sole_reader_site(stage).ok()?,
                stage,
            }),
            Self::MacroBinding { index, binding } => Reply::command(Action::UnbindMacro {
                index,
                binding: Some(binding),
            }),
            Self::FilterEnvSource(device) => {
                if doc.project().device(device).is_some_and(
                    |(_, d)| matches!(d.kind, EffectKind::Filter(fp) if fp.env_node_id.is_some()),
                ) {
                    Reply::command(Action::SetFilterEnvSource { device, node: None })
                } else {
                    Reply::Message(
                        "Filter already uses the Groove Bank · choose a node to replace it".into(),
                    )
                }
            }
            _ => return None,
        })
    }
    pub(super) fn remove_mix_target(row: Option<Self>) -> Reply {
        match row {
            Some(Self::Effect(device)) => Reply::command(Action::DeleteEffect { device }),
            Some(Self::Param(ParamRef::Send {
                rack: RackRef::Rack(rack),
                target,
            })) => Reply::command(Action::SetRackSend {
                rack,
                target,
                amount: None,
            }),
            Some(Self::Duck { id, .. }) => Reply::command(Action::DeleteDuck { duck: id }),
            _ => Reply::Message("Select an insert, send or duck to remove it".into()),
        }
    }
    pub(super) fn reset_mix_target(row: Option<Self>) -> Reply {
        match row {
            Some(Self::Effect(device)) => Reply::command(Action::SetEffectBypass {
                device,
                bypassed: false,
            }),
            Some(Self::Param(addr)) => Reply::command(HandGesture::Reset(addr)),
            Some(Self::RackOutput(rack)) => Reply::command(Action::SetRackOutput {
                rack,
                output: RackRef::Master,
            }),
            Some(Self::Duck { id, .. }) => Reply::Select(SelectionEdit::DuckField {
                id,
                field: DuckField::Depth,
                edit: crate::controls::DuckEdit::Reset,
            }),
            _ => Reply::Done,
        }
    }
}

impl TargetVerb {
    pub(super) fn sample(
        self,
        playback: &Playback,
        w: &workspace::Workspace,
        assets: &AssetCatalogs,
    ) -> Result<Reply> {
        use crate::state::SampleToolbarField;
        use sample_deck::{SampleCommand, SampleEdit, SliceEdit};
        use TargetVerb::*;
        let doc = playback.document();
        let Some((rack, zone, module)) = w.resolve_sample_deck_target(doc.project()) else {
            return Ok(Reply::Done);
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
            AuditionTarget => Reply::SampleCommand(key, SampleCommand::Audition),
            ComposeOrCreate => Reply::SampleEdit(SampleEdit::Slices(key, SliceEdit::Split)),
            DeleteOrClear => Reply::SampleEdit(SampleEdit::Slices(key, SliceEdit::Remove)),
            DeleteContainer => Reply::SampleCommand(key, SampleCommand::ClearSlices),
            ResetDefault => sample_deck::SampleLens::new(doc, w, assets, key)?.reset(),
            RenameOrProperties => Reply::SampleCommand(
                key,
                SampleCommand::RenameSlice(marker().context("No slice at the cursor")?),
            ),
            ActivateOrOpen if assets.resolved().sample(key).is_none() => {
                sample_deck::assign_sample(key)
            }
            ActivateOrOpen if field == SampleToolbarField::SnapZero => {
                Reply::SampleSetting(workspace::SampleSetting::SnapZero(!w.sample().snap_zero()))
            }
            ActivateOrOpen if field == SampleToolbarField::Cursor => Reply::SampleCommand(
                key,
                marker().map_or(SampleCommand::Audition, SampleCommand::RenameSlice),
            ),
            ActivateOrOpen | ExactValueEntry => value_editor::Fields::new(playback, w, assets)
                .begin_sample_toolbar_value_input(field)?,
            _ => Reply::Done,
        })
    }
}
