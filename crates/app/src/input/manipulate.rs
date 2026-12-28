//! Direct sculpting helpers:
//! - focused effect lookup for palette / radial reordering (`focused_effect_for_reorder`)
//! - universal reset-to-default (`handle_reset_focused`)
use super::*;

impl App {
    pub(crate) fn focused_effect_for_reorder(&self) -> Option<Id> {
        match self.detail() {
            Detail::Effect(id) => Some(id),
            Detail::Rack(_) => self
                .control_descriptors()
                .get(self.workspace().control_cursor())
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
            return match self.focused_sample_target() {
                Some(target) => self.reset_sample_deck(target),
                None => Ok(Outcome::default()),
            };
        }
        if self.devices_focused() {
            return if self.capture().devices().tab == DevicesTab::Audio {
                self.reset_audio_deck_row()
            } else {
                self.reset_midi_deck_row()
            };
        }
        if self.deck_focused() {
            if let Some(id) = self.detail_voice_rack_id() {
                if self.workspace().rack_ui().tab == RackTab::Patchbay {
                    return self.reset_patchbay_cable(id);
                }
            }
            return self.reset_focused_control();
        }
        if self.mixer_canvas_focused() {
            self.clamp_mixer_slot();
            return match self.mixer_ui().slot() {
                MixerSlot::Fader => self.reset_param_default(ParamRef::Out {
                    rack: self.selected_rack(),
                    param: OutParam::Gain,
                }),
                MixerSlot::Pan => self.reset_param_default(ParamRef::Out {
                    rack: self.selected_rack(),
                    param: OutParam::Pan,
                }),
                MixerSlot::Send(idx) => {
                    if let Some((rack_id, target)) = self.mixer_focused_send(idx) {
                        self.reset_param_default(ParamRef::Send {
                            rack: RackRef::Rack(rack_id),
                            target,
                        })
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Duck(idx) => {
                    if let Some(id) = self.mixer_focused_duck(idx) {
                        let mut duck = self
                            .doc()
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
