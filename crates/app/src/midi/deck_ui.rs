//! MIDI Controller Deck (`Cmd/Ctrl+D`) key handling and deck UI.
//!
//! Layout contract (`docs/spec/lenses-and-interaction.md` §4B & §4D):
//! - `DEVICE & PROFILE` vertical group (rows `0..5`: `IN`, `OUT`, `Profile`, `Pads`, `Pickup`)
//!   directly above `MAPPINGS` (`5..5 + len`).
//! - `↑`/`↓` walks smoothly across both groups; `Tab` jumps between groups; `←`/`→` cycles values.
//! - Direct 1-click or `Enter` opens port/profile/mode picker (or toggles Pickup / arms MIDI Learn
//!   on mapping rows); `0` resets.
use super::MidiDeckRow;
use crate::*;
use cadence_core::midi_map::{MidiFeedback, MidiPadMode, MidiProfile};

impl App {
    pub(crate) fn set_midi_in_port_choice(&mut self, next: Option<String>) -> Outcome {
        self.preferences.midi_input(next.clone());
        self.maybe_persist_config();
        self.feedback.show(match &next {
            Some(p) => format!("Connecting MIDI input → {p}"),
            None => "Disconnecting MIDI input".into(),
        });
        Outcome {
            midi_connect: MidiConnectRequest {
                input: Some(next.into()),
                output: None,
            },
            ..Outcome::default()
        }
    }

    pub(crate) fn set_midi_out_port_choice(&mut self, next: Option<String>) -> Outcome {
        self.preferences.midi_output(next.clone());
        self.maybe_persist_config();
        self.feedback.show(match &next {
            Some(p) => format!("Connecting MIDI output → {p}"),
            None => "Disconnecting MIDI output".into(),
        });
        Outcome {
            midi_connect: MidiConnectRequest {
                input: None,
                output: Some(next.into()),
            },
            ..Outcome::default()
        }
    }

    pub(crate) fn set_midi_pad_mode_choice(&mut self, mode: MidiPadMode) -> Outcome {
        self.preferences.pad_mode(mode);
        self.maybe_persist_config();
        self.feedback.show(format!("MIDI Pads → {}", mode.label()));
        let mut out = Outcome::default();
        out.midi_feedback.push(MidiFeedback::Display {
            line1: "Pad Mode".into(),
            line2: mode.label().into(),
            value_bar: None,
        });
        self.sync_midi_feedback(&mut out);
        out
    }

    pub(crate) fn set_midi_pickup_choice(&mut self, enabled: bool) -> Outcome {
        self.preferences.pickup(enabled);
        self.maybe_persist_config();
        self.reset_midi_pickup();
        self.feedback.show(format!(
            "MIDI Soft Pickup → {}",
            if enabled { "On" } else { "Off" }
        ));
        Outcome::default()
    }

    /// Switch to built-in MIDI profile `id`, clearing any loaded custom profile (and optionally
    /// clearing custom user mappings when confirmed by the user).
    pub(crate) fn apply_builtin_midi_profile(
        &mut self,
        id: &str,
        clear_user_mappings: bool,
    ) -> Outcome {
        let prof = self.preferences.builtin_profile(id, clear_user_mappings);
        self.activate_midi_profile(None);
        self.maybe_persist_config();
        self.feedback.show(format!(
            "MIDI Profile → {} ({} bindings · feedback: {})",
            prof.name,
            prof.mappings.len(),
            prof.feedback.label()
        ));
        Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        }
    }

    /// Guard switching built-in profiles behind the Confirm overlay whenever a custom `.midi.json`
    /// profile or user-learned mappings would be discarded.
    pub(crate) fn request_switch_midi_profile(&mut self, target_id: &str) -> Outcome {
        let prof = MidiProfile::by_id(target_id);
        let would_discard =
            self.midi().custom_profile().is_some() || !self.config().midi_mappings.is_empty();
        if would_discard {
            self.open_confirm_overlay(ConfirmAction::SwitchMidiProfile(prof.id));
            self.feedback
                .show(format!("Confirm switch to {}", prof.name));
            return Outcome::default();
        }
        self.apply_builtin_midi_profile(&prof.id, false)
    }

    /// Clear all user-learned MIDI mappings (called after Confirm).
    pub(crate) fn clear_user_midi_mappings(&mut self) -> Outcome {
        let count = self.preferences.clear_mappings();
        self.midi_bindings_changed();
        self.feedback.show(format!(
            "Cleared {count} user MIDI mapping{}",
            if count == 1 { "" } else { "s" }
        ));
        Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        }
    }

    /// Reset the focused MIDI Deck row to its default configuration (`0` / `Alt+Left-Click`).
    pub(crate) fn reset_midi_deck_row(&mut self) -> Result<Outcome> {
        self.capture
            .constrain_midi_rows(self.effective_midi_mappings().len());
        match MidiDeckRow::from_index(self.midi().cursor()) {
            Some(MidiDeckRow::In) => Ok(self.set_midi_in_port_choice(None)),
            Some(MidiDeckRow::Out) => Ok(self.set_midi_out_port_choice(None)),
            Some(MidiDeckRow::Profile) => Ok(self.request_switch_midi_profile("generic")),
            Some(MidiDeckRow::Pads) => Ok(self.set_midi_pad_mode_choice(MidiPadMode::Notes)),
            Some(MidiDeckRow::Pickup) => Ok(self.set_midi_pickup_choice(true)),
            None => {
                let mappings = self.effective_midi_mappings();
                if let Some((mapping, is_user)) =
                    mappings.get(self.midi().cursor() - MidiDeckRow::COUNT)
                {
                    if *is_user {
                        self.preferences.reset_mapping(mapping.id);
                        self.midi_bindings_changed();
                        self.feedback
                            .show("Reset mapping mode → Abs (normal)".into());
                    }
                }
                Ok(Outcome::default())
            }
        }
    }

    /// Primary `Enter` action on the focused MIDI Deck row:
    /// opens port/profile/pad picker on `DEVICE & PROFILE`, toggles Pickup, or arms MIDI Learn on `MAPPINGS`.
    pub(crate) fn activate_midi_deck_row(&mut self) -> Result<Outcome> {
        self.capture
            .constrain_midi_rows(self.effective_midi_mappings().len());
        match MidiDeckRow::from_index(self.midi().cursor()) {
            Some(MidiDeckRow::In) => self.open_midi_port_picker(true),
            Some(MidiDeckRow::Out) => self.open_midi_port_picker(false),
            Some(MidiDeckRow::Profile) => self.open_midi_profile_picker(),
            Some(MidiDeckRow::Pads) => self.open_midi_pad_mode_picker(),
            Some(MidiDeckRow::Pickup) => {
                Ok(self.set_midi_pickup_choice(!self.config().midi_pickup))
            }
            None => Ok(self.toggle_midi_learn()),
        }
    }

    pub(crate) fn rescan_midi_ports(&mut self) -> Outcome {
        self.feedback.show("Rescanning OS MIDI ports…".into());
        Outcome {
            midi_rescan: true,
            ..Outcome::default()
        }
    }

    pub(crate) fn toggle_focused_midi_mapping_invert(&mut self) {
        let mappings = self.effective_midi_mappings();
        self.capture.constrain_midi_rows(mappings.len());
        let Some(map_idx) = self.midi().cursor().checked_sub(MidiDeckRow::COUNT) else {
            self.feedback
                .show("Select a mapping row to toggle invert".into());
            return;
        };
        if let Some((mapping, is_user)) = mappings.get(map_idx).cloned() {
            let inv = match self.preferences.invert_mapping(mapping, is_user) {
                Ok(inverted) => inverted,
                Err(error) => {
                    self.feedback.show(error.to_string());
                    return;
                }
            };
            self.midi_bindings_changed();
            self.feedback.show(format!(
                "Mapping invert → {}",
                if inv { "On" } else { "Off" }
            ));
        }
    }

    pub(crate) fn delete_focused_midi_mapping(&mut self) {
        let mappings = self.effective_midi_mappings();
        self.capture.constrain_midi_rows(mappings.len());
        let Some(map_idx) = self.midi().cursor().checked_sub(MidiDeckRow::COUNT) else {
            self.feedback
                .show("Select a user MIDI mapping to remove it".into());
            return;
        };
        if let Some((mapping, is_user)) = mappings.get(map_idx) {
            if *is_user {
                let id = mapping.id;
                let label = mapping.label.clone();
                self.preferences.remove_mapping(id);
                self.midi_bindings_changed();
                self.feedback.show(format!("Removed user mapping: {label}"));
            } else {
                self.feedback
                    .show("Built-in mapping · relearn the control or switch profiles".into());
            }
        }
    }

    pub(crate) fn request_clear_midi_mappings(&mut self) {
        if self.config().midi_mappings.is_empty() {
            self.feedback.show("No user MIDI mappings to clear".into());
        } else {
            self.open_confirm_overlay(ConfirmAction::ClearMidiMappings);
            self.feedback.show(format!(
                "Clear all user MIDI mappings ({})?",
                self.config().midi_mappings.len()
            ));
        }
    }
}
