//! Shared commands bind an intent to a session operation after input resolution.
use super::*;
#[cfg(test)]
use crate::live_session::MixFlag;

/// Narrow outcome of requesting deletion of a musical entity.
pub(in crate::controller) enum DeleteOutcome {
    Confirm(String),
    Author(Box<SongOp>),
    RemoveZone { rack: Id, zone: u16 },
}

impl crate::Editor {
    pub(crate) fn save_as_command(&self, tab: DevicesTab) -> StudioCommand {
        if self.take_focused() {
            StudioCommand::FileHub(crate::FileHubTarget::SaveTake)
        } else if self.devices_focused() && tab == DevicesTab::Midi {
            StudioCommand::FileHub(crate::FileHubTarget::SaveMidiProfile)
        } else {
            StudioCommand::file_tab(FileHubTab::Save)
        }
    }

    pub fn devices_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Midi)
    }

    pub(in crate::controller) fn request_delete_entity(
        &mut self,
        doc: &Document,
        entity: EntityRef,
    ) -> Result<DeleteOutcome> {
        let (confirmation, detail) = match entity {
            EntityRef::Rack(RackRef::Master) => bail!("Master rack cannot be deleted"),
            EntityRef::Rack(RackRef::Rack(id)) => {
                (ConfirmAction::DeleteRack(id), doc.rack_delete_summary(id)?)
            }
            EntityRef::Effect(id) => (
                ConfirmAction::DeleteEffect(id),
                doc.effect_delete_summary(id)?,
            ),
            EntityRef::Lane(id) => (ConfirmAction::DeleteLane(id), doc.lane_delete_summary(id)?),
            EntityRef::Section(id) => (
                ConfirmAction::DeleteSection(id),
                doc.section_delete_summary(id)?,
            ),
            EntityRef::Node(id) => (ConfirmAction::DeleteNode(id), doc.node_delete_summary(id)?),
            EntityRef::Placement(placement) => {
                return Ok(DeleteOutcome::Author(Box::new(
                    ScoreEdit::DeletePlacement { placement }.into(),
                )))
            }
            EntityRef::Zone { rack, zone } => return Ok(DeleteOutcome::RemoveZone { rack, zone }),
            EntityRef::Module { rack, zone, module } => {
                return Ok(DeleteOutcome::Author(Box::new(
                    RackOp::RemoveModule { rack, zone, module }.into(),
                )))
            }
            EntityRef::Cable { rack, zone, cable } => {
                return Ok(DeleteOutcome::Author(Box::new(
                    RackOp::DisconnectCable { rack, zone, cable }.into(),
                )))
            }
            EntityRef::RackMod { rack, modulator } => {
                return Ok(DeleteOutcome::Author(Box::new(
                    RackOp::RemoveModulator { rack, modulator }.into(),
                )))
            }
            EntityRef::RackModLink { rack, link } => {
                return Ok(DeleteOutcome::Author(Box::new(
                    RackOp::RemoveModLink { rack, link }.into(),
                )))
            }
            EntityRef::Modulation(modulation) => {
                return Ok(DeleteOutcome::Author(Box::new(
                    ParamOp::DeleteModulation { modulation }.into(),
                )))
            }
            EntityRef::Duck(duck) => {
                return Ok(DeleteOutcome::Author(Box::new(
                    RackOp::DeleteDuck { duck }.into(),
                )))
            }
            other => bail!("{} entities cannot be deleted here", other.badge()),
        };
        self.open_confirm_overlay(confirmation);
        Ok(DeleteOutcome::Confirm(detail.replace('\n', " · ")))
    }

    pub(in crate::controller) fn wrap(
        &mut self,
        doc: &Document,
        command: StudioCommand,
    ) -> Result<Box<PropertySheet>> {
        let Some(site) = self.workspace().active_chain_site(doc) else {
            if command == StudioCommand::WrapTransform {
                let w = self.workspace();
                ensure!(
                    !w.arrange_canvas_focused()
                        || !w
                            .selection()
                            .placement()
                            .and_then(|id| w.arrange().block(doc.project(), id))
                            .is_some_and(|b| b.is_silence()),
                    "Cannot wrap a silence block with a transform"
                );
                let node = w
                    .selection()
                    .node()
                    .context("Select a placement, launch slot or node to wrap")?;
                return Ok(self.begin_authoring(Draft::derive(Some(node))));
            }
            bail!("Select a placement, launchable, or Notes node to attach a transform");
        };
        self.wrap_site(
            doc,
            site,
            match command {
                StudioCommand::AddControlTransform => Wrap::Control(None),
                StudioCommand::AddVelocityTransform => Wrap::Velocity,
                _ => Wrap::Choose,
            },
        )
    }

    pub(in crate::controller) fn wrap_site(
        &mut self,
        doc: &Document,
        site: ChainSite,
        kind: Wrap,
    ) -> Result<Box<PropertySheet>> {
        let (input, reader) = doc.chain_site_reads(site)?;
        let project = doc.project();
        Ok(self.begin_authoring(match kind {
            Wrap::Choose => Draft::wrap(project, site, input, reader),
            Wrap::Velocity => Draft::wrap_velocity(project, site, input, reader),
            Wrap::Control(target) => Draft::wrap_control(project, site, input, reader, target),
        }))
    }
}

pub(in crate::controller) enum Wrap {
    Choose,
    Velocity,
    Control(Option<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_ref_verbs_mute_solo_rename_and_guard_master_consistently() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/virtual/demo.json"))
            .expect("in-memory app");
        let lane_id = app.document().project().lanes[0].id;
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let section_id = app.document().project().sections[0].id;

        // Lane and rack switches share the same operation.
        assert!(!app.playback().stage().effective_lane_flag(
            app.document(),
            lane_id,
            crate::live_session::MixFlag::Mute
        ));
        app.toggle_mix(MixTarget::Lane(lane_id), MixFlag::Mute)
            .unwrap();
        assert!(app.playback().stage().effective_lane_flag(
            app.document(),
            lane_id,
            crate::live_session::MixFlag::Mute
        ));
        app.toggle_mix(MixTarget::Lane(lane_id), MixFlag::Mute)
            .unwrap();
        assert!(!app.playback().stage().effective_lane_flag(
            app.document(),
            lane_id,
            crate::live_session::MixFlag::Mute
        ));

        assert!(!app.document().flags().rack_solo(RackRef::Rack(rack_id)));
        app.toggle_mix(MixTarget::Rack(RackRef::Rack(rack_id)), MixFlag::Solo)
            .unwrap();
        assert!(app.document().flags().rack_solo(RackRef::Rack(rack_id)));

        // Master delete and rename are uniformly guarded.
        assert!(app
            .studio(crate::StudioCommand::DeleteEntity(EntityRef::Rack(
                RackRef::Master
            )))
            .is_err());
        assert!(app
            .studio(crate::StudioCommand::RenameEntity(EntityRef::Rack(
                RackRef::Master
            )))
            .is_err());

        // Section rename flows through the unified EntityRef rename prompt.
        app.studio(crate::StudioCommand::RenameEntity(EntityRef::Section(
            section_id,
        )))
        .unwrap();
        app.press_keys([KeyStep::text("Intro Prime"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.document().project().section(section_id).unwrap().name,
            "Intro Prime"
        );
    }
}
