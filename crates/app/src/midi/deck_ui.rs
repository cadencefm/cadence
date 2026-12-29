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
        self.preferences_mut().midi_input(next.clone());
        self.maybe_persist_config();
        self.set_status(match &next {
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
        self.preferences_mut().midi_output(next.clone());
        self.maybe_persist_config();
        self.set_status(match &next {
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
        self.preferences_mut().pad_mode(mode);
        self.maybe_persist_config();
        self.set_status(format!("MIDI Pads → {}", mode.label()));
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
        self.preferences_mut().pickup(enabled);
        self.maybe_persist_config();
        self.reset_midi_pickup();
        self.set_status(format!(
            "MIDI Soft Pickup → {}",
            if enabled { "On" } else { "Off" }
        ));
        Outcome::default()
    }

    /// Find a controller profile by the name of its file.
    fn listed_midi_profile(&self, id: &str) -> Result<MidiProfile> {
        let controllers = self.controllers();
        controllers.find(id).cloned().with_context(|| {
            let ids: Vec<&str> = controllers.profiles().map(|p| &*p.id).collect();
            format!("No MIDI profile '{id}'; use {}", ids.join(", "))
        })
    }

    /// Switch to the listed MIDI profile `id`, unloading any custom profile (and optionally
    /// clearing custom user mappings when confirmed by the user).
    pub(crate) fn switch_midi_profile(
        &mut self,
        id: &str,
        clear_user_mappings: bool,
    ) -> Result<Outcome> {
        let prof = self.listed_midi_profile(id)?;
        self.preferences_mut().listed_profile(prof.id);
        if clear_user_mappings {
            self.preferences_mut().clear_mappings();
        }
        self.activate_midi_profile(None);
        self.maybe_persist_config();
        self.set_status(format!(
            "MIDI Profile → {} ({} bindings · feedback: {})",
            prof.name,
            prof.mappings.len(),
            prof.feedback.label()
        ));
        Ok(Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        })
    }

    /// Guard switching listed profiles behind the Confirm overlay whenever a custom `.midi.json`
    /// profile, user-learned mappings or the only copy of a profile would be discarded.
    pub(crate) fn request_switch_midi_profile(&mut self, target_id: &str) -> Result<Outcome> {
        let prof = self.listed_midi_profile(target_id)?;
        let would_discard = self.midi().custom_profile().is_some()
            || !self.config().midi_mappings.is_empty()
            || (self.midi_profile_is_the_only_copy() && prof.id != self.active_midi_profile().id);
        if would_discard {
            self.open_confirm_overlay(ConfirmAction::SwitchMidiProfile(prof.id));
            self.set_status(format!("Confirm switch to {}", prof.name));
            return Ok(Outcome::default());
        }
        self.switch_midi_profile(&prof.id, false)
    }

    /// Clear all user-learned MIDI mappings (called after Confirm).
    pub(crate) fn clear_user_midi_mappings(&mut self) -> Outcome {
        let count = self.preferences_mut().clear_mappings();
        self.midi_bindings_changed();
        self.set_status(format!(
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
        self.constrain_midi_rows();
        match MidiDeckRow::from_index(self.midi().cursor()) {
            Some(MidiDeckRow::In) => Ok(self.set_midi_in_port_choice(None)),
            Some(MidiDeckRow::Out) => Ok(self.set_midi_out_port_choice(None)),
            Some(MidiDeckRow::Profile) => self.request_switch_midi_profile(MidiProfile::GENERIC_ID),
            Some(MidiDeckRow::Pads) => Ok(self.set_midi_pad_mode_choice(MidiPadMode::Notes)),
            Some(MidiDeckRow::Pickup) => Ok(self.set_midi_pickup_choice(true)),
            None => {
                let mappings = self.effective_midi_mappings();
                if let Some((mapping, is_user)) =
                    mappings.get(self.midi().cursor() - MidiDeckRow::COUNT)
                {
                    if *is_user {
                        self.preferences_mut().reset_mapping(mapping.id);
                        self.midi_bindings_changed();
                        self.set_status("Reset mapping mode → Abs (normal)");
                    }
                }
                Ok(Outcome::default())
            }
        }
    }

    /// Primary `Enter` action on the focused MIDI Deck row:
    /// opens port/profile/pad picker on `DEVICE & PROFILE`, toggles Pickup, or arms MIDI Learn on `MAPPINGS`.
    pub(crate) fn activate_midi_deck_row(&mut self) -> Result<Outcome> {
        self.constrain_midi_rows();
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
        self.set_status("Rescanning OS MIDI ports…");
        Outcome {
            midi_rescan: true,
            ..Outcome::default()
        }
    }

    pub(crate) fn toggle_focused_midi_mapping_invert(&mut self) {
        let mappings = self.effective_midi_mappings();
        self.capture_mut().constrain_midi_rows(mappings.len());
        let Some(map_idx) = self.midi().cursor().checked_sub(MidiDeckRow::COUNT) else {
            self.set_status("Select a mapping row to toggle invert");
            return;
        };
        if let Some((mapping, is_user)) = mappings.get(map_idx).cloned() {
            let inv = match self.preferences_mut().invert_mapping(mapping, is_user) {
                Ok(inverted) => inverted,
                Err(error) => {
                    self.set_status(error.to_string());
                    return;
                }
            };
            self.midi_bindings_changed();
            self.set_status(format!(
                "Mapping invert → {}",
                if inv { "On" } else { "Off" }
            ));
        }
    }

    pub(crate) fn delete_focused_midi_mapping(&mut self) {
        let mappings = self.effective_midi_mappings();
        self.capture_mut().constrain_midi_rows(mappings.len());
        let Some(map_idx) = self.midi().cursor().checked_sub(MidiDeckRow::COUNT) else {
            self.set_status("Select a user MIDI mapping to remove it");
            return;
        };
        if let Some((mapping, is_user)) = mappings.get(map_idx) {
            if *is_user {
                let id = mapping.id;
                let label = mapping.label.clone();
                self.preferences_mut().remove_mapping(id);
                self.midi_bindings_changed();
                self.set_status(format!("Removed user mapping: {label}"));
            } else {
                self.set_status("Built-in mapping · relearn the control or switch profiles");
            }
        }
    }

    pub(crate) fn request_clear_midi_mappings(&mut self) {
        if self.config().midi_mappings.is_empty() {
            self.set_status("No user MIDI mappings to clear");
        } else {
            self.open_confirm_overlay(ConfirmAction::ClearMidiMappings);
            self.set_status(format!(
                "Clear all user MIDI mappings ({})?",
                self.config().midi_mappings.len()
            ));
        }
    }
}
