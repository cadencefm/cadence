//! Direct sculpting helpers:
//! - focused effect lookup for palette / radial reordering (`focused_effect_for_reorder`)
//! - universal reset-to-default (`handle_reset_focused`)
use super::*;

impl App {
    pub(crate) fn focused_effect_for_reorder(&self) -> Option<Id> {
        match self.detail {
            Detail::Effect(id) => Some(id),
            Detail::Channel(_) => self
                .control_descriptors()
                .get(self.control_cursor)
                .and_then(|c| match c.target {
                    ControlTarget::Effect(id) => Some(id),
                    _ => None,
                }),
            _ => None,
        }
    }

    /// Universal reset-to-default (`0` / `Alt+Left-Click`) for the focused scalar parameter
    /// across control decks, Mixer, Macros, Devices, Sample, and Rack Patchbay.
    pub(crate) fn handle_reset_focused(&mut self) -> Result<Outcome> {
        if self.macros_focused() {
            return self.reset_macro_focused();
        }
        if self.sample_deck_focused() {
            return self.reset_sample_deck_focused();
        }
        if self.devices_focused() {
            return if self.devices.tab == DevicesTab::Audio {
                self.reset_audio_deck_row()
            } else {
                self.reset_midi_deck_row()
            };
        }
        if self.deck_focused() {
            if let Detail::Instrument(id) = self.detail {
                if self.rack_ui.tab == RackTab::Patchbay {
                    return self.reset_patchbay_cable(id);
                }
            }
            return self.reset_focused_control();
        }
        if self.mixer_canvas_focused() {
            self.clamp_mixer_slot();
            return match self.view_state.mixer_slot {
                MixerSlot::Fader => self.reset_param_default(ParamAddress::Channel {
                    channel: self.selected_channel,
                    param: ChannelParam::Gain,
                }),
                MixerSlot::Pan => self.reset_param_default(ParamAddress::Channel {
                    channel: self.selected_channel,
                    param: ChannelParam::Pan,
                }),
                MixerSlot::Send(idx) => {
                    if let Some((ch, target)) = self.mixer_focused_send(idx) {
                        self.reset_param_default(ParamAddress::Send {
                            channel: ChannelRef::Channel(ch),
                            target,
                        })
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Duck(idx) => {
                    if let Some(id) = self.mixer_focused_duck(idx) {
                        let mut duck = self
                            .doc
                            .project()
                            .ducks
                            .iter()
                            .find(|d| d.id == id)
                            .context("Duck missing")?
                            .clone();
                        duck.depth = 0.0;
                        let label = format!("Reset {} depth → 0%", duck.name);
                        self.commit(vec![Edit::PutDuck { duck }], label)
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Insert(_) | MixerSlot::Output => Ok(Outcome::default()),
            };
        }
        Ok(Outcome::default())
    }
}
