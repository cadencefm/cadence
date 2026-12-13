use super::*;

/// Mixer commands dispatched through [`App::apply`].
#[derive(Clone, Debug, PartialEq)]
pub enum MixerOp {
    SelectMixerRack(RackRef),
    OpenRack(RackRef),
    SelectMixerSlot(MixerSlot),
    ToggleRackMute(RackRef),
    ToggleRackSolo(RackRef),
    OpenRackEffect { rack: RackRef, slot: usize },
}

impl MixerOp {
    pub(in crate::controller::editor) fn resolve(
        self,
        project: &Project,
        workspace: &mut crate::workspace::Workspace,
    ) -> Result<Reply> {
        Ok(match self {
            Self::SelectMixerRack(rack) => {
                if !workspace.select_mixer_strip(project, rack) {
                    return Ok(Reply::Done);
                }
                workspace.follow_selection(project);
                Reply::Message(workspace.mixer_slot_status(project))
            }
            Self::SelectMixerSlot(slot) => Reply::command(Cursor::Mixer(slot)),
            Self::OpenRack(rack) => Reply::command(StudioCommand::OpenRack(rack)),
            Self::ToggleRackMute(rack) => {
                Reply::command(Command::ToggleMute(MixTarget::Rack(rack)))
            }
            Self::ToggleRackSolo(rack) => {
                Reply::command(Command::ToggleSolo(MixTarget::Rack(rack)))
            }
            Self::OpenRackEffect { rack, slot } => project
                .rack_chain(rack)
                .and_then(|chain| chain.get(slot))
                .map_or(Reply::Done, |device| {
                    Reply::command(StudioCommand::OpenEffect(device.id))
                }),
        })
    }
}
