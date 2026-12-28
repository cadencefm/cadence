//! Direct sculpting helpers:
//! - universal reset-to-default (`handle_reset_focused`)
use super::*;

impl App {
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
        }
        self.reset_focused_control()
    }
}
