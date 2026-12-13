use super::*;
use crate::live_session::MixFlag;

/// Mixer commands dispatched through [`App::apply_pointer_op`].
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
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::SelectMixerRack(rack) => {
                if app
                    .editor
                    .workspace
                    .select_mixer_strip(app.playback.project(), rack)
                {
                    app.follow_deck();
                    app.set_status(app.mixer_slot_status());
                }
                Ok(Outcome::default())
            }
            Self::OpenRack(rack) => {
                if app.rack_ref(rack).is_some() {
                    app.open_rack(rack)?;
                }
                Ok(Outcome::default())
            }
            Self::SelectMixerSlot(slot) => {
                app.set_mixer_slot(slot);
                app.set_status(app.mixer_slot_status());
                Ok(Outcome::default())
            }
            Self::ToggleRackMute(rack) => app.apply(MixTarget::Rack(rack).toggle(MixFlag::Mute)),
            Self::ToggleRackSolo(rack) => app.apply(MixTarget::Rack(rack).toggle(MixFlag::Solo)),
            Self::OpenRackEffect { rack, slot } => {
                if let Some(device) = app.rack_chain(rack).get(slot).map(|d| d.id) {
                    app.open_effect(device)?;
                }
                Ok(Outcome::default())
            }
        }
    }
}
