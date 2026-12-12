use super::*;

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
                if app.out_strip(rack).is_some() {
                    app.set_selected_rack(rack);
                    app.clamp_mixer_slot();
                    app.follow_deck();
                    app.feedback.show(app.mixer_slot_status());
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
                app.feedback.show(app.mixer_slot_status());
                Ok(Outcome::default())
            }
            Self::ToggleRackMute(rack) => {
                app.set_rack_muted(rack, !app.doc.flags().rack_muted(rack))
            }
            Self::ToggleRackSolo(rack) => {
                if rack == RackRef::Master {
                    app.feedback.show("Master cannot be soloed".into());
                    return Ok(Outcome::default());
                }
                app.set_rack_solo(rack, !app.doc.flags().rack_solo(rack))
            }
            Self::OpenRackEffect { rack, slot } => {
                if let Some(device) = app.rack_chain(rack).get(slot).map(|d| d.id) {
                    app.open_effect(device)?;
                }
                Ok(Outcome::default())
            }
        }
    }
}
