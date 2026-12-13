use super::*;

/// Mixer commands dispatched through [`App::pointer_mixer`].
#[derive(Clone, Debug, PartialEq)]
pub enum MixerOp {
    SelectMixerRack(RackRef),
    OpenRack(RackRef),
    SelectMixerSlot(MixerSlot),
    ToggleRackMute(RackRef),
    ToggleRackSolo(RackRef),
    OpenRackEffect { rack: RackRef, slot: usize },
}

/// Mixer pointer clicks can only select strips/slots, visit a rack/effect, or toggle live mute/solo.
pub(in crate::controller) enum MixerOutcome {
    Done,
    Message(String),
    Cursor(Cursor),
    Visit(crate::workspace::Visit),
    ToggleMix(RackRef, MixFlag),
}

impl MixerOp {
    pub(in crate::controller) fn resolve(
        self,
        project: &Project,
        workspace: &mut crate::workspace::Workspace,
    ) -> MixerOutcome {
        use crate::workspace::Visit;
        match self {
            Self::SelectMixerRack(rack) => {
                if !workspace.select_mixer_strip(project, rack) {
                    return MixerOutcome::Done;
                }
                workspace.follow_selection(project);
                MixerOutcome::Message(workspace.mixer_slot_status(project))
            }
            Self::SelectMixerSlot(slot) => MixerOutcome::Cursor(Cursor::Mixer(slot)),
            Self::OpenRack(rack) => MixerOutcome::Visit(Visit::Rack(rack)),
            Self::ToggleRackMute(rack) => MixerOutcome::ToggleMix(rack, MixFlag::Mute),
            Self::ToggleRackSolo(rack) => MixerOutcome::ToggleMix(rack, MixFlag::Solo),
            Self::OpenRackEffect { rack, slot } => project
                .rack_chain(rack)
                .and_then(|chain| chain.get(slot))
                .map_or(MixerOutcome::Done, |device| {
                    MixerOutcome::Visit(Visit::Effect(device.id))
                }),
        }
    }
}
