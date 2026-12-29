//! Changing which controller profile is in use. A change is planned first, so the question names
//! exactly what the musician gives up, and only a planned change can be carried out.
use crate::confirm::ConfirmAction;
use crate::*;
use cadence_core::midi_map::MidiProfile;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ProfileChoice {
    /// One on the list, by the name of its file.
    Listed(String),
    /// A file from anywhere.
    File(PathBuf),
}

/// A change of profile and what it costs, both settled when the musician chose it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProfileChange {
    to: ProfileChoice,
    name: String,
    costs: Vec<String>,
}

impl ProfileChange {
    pub(crate) fn question(&self) -> String {
        format!("Switch profile to {}? {}", self.name, self.costs.join(" "))
    }
}

impl App {
    /// Change to another profile, asking first if that would lose anything.
    pub(crate) fn request_midi_profile(&mut self, to: ProfileChoice) -> Result<Outcome> {
        let change = self.plan_midi_profile_change(to)?;
        if change.costs.is_empty() {
            return self.change_midi_profile(change);
        }
        let status = format!("Confirm switch to {}", change.name);
        self.open_confirm_overlay(ConfirmAction::ChangeMidiProfile(change));
        self.set_status(status);
        Ok(Outcome::default())
    }

    /// Carry out a change that costs nothing, or that the musician has agreed to.
    pub(crate) fn change_midi_profile(&mut self, change: ProfileChange) -> Result<Outcome> {
        match change.to {
            ProfileChoice::Listed(id) => {
                let profile = self.listed_midi_profile(&id)?;
                self.preferences_mut().clear_mappings();
                Ok(self.use_listed_midi_profile(profile))
            }
            ProfileChoice::File(path) => {
                let out = self.use_midi_profile_file(&path)?;
                self.overlays_mut().take_file_hub();
                Ok(out)
            }
        }
    }

    /// A script says what it wants, so nothing is asked and learned controls stay on top.
    pub(crate) fn apply_set_midi_profile(&mut self, id: &str) -> Result<Outcome> {
        self.rescan_controllers();
        let profile = self.listed_midi_profile(id)?;
        Ok(self.use_listed_midi_profile(profile))
    }

    fn plan_midi_profile_change(&mut self, to: ProfileChoice) -> Result<ProfileChange> {
        // Files may have come or gone since the last look.
        self.rescan_controllers();
        let in_use = self.active_midi_profile();
        let custom = self.midi().custom_profile().is_some();
        let (name, listed) = match &to {
            ProfileChoice::Listed(id) => (self.listed_midi_profile(id)?.name, Some(id)),
            ProfileChoice::File(path) => (self.io().load_midi_profile(path)?.name, None),
        };
        let mut costs = Vec::new();
        if custom {
            if self.midi().custom_profile_error().is_some() {
                costs.push(format!("Loses {}, whose file can't be read.", in_use.name));
            } else if listed.is_some() {
                costs.push(format!("Unloads custom profile '{}'.", in_use.name));
            }
        } else if self.controllers().file_is_gone(&in_use.id) && listed != Some(&in_use.id) {
            costs.push(format!("Loses {}, whose file is gone.", in_use.name));
        }
        // Another file goes underneath the learned controls. The list starts afresh.
        if listed.is_some() {
            match self.config().midi_mappings.len() {
                0 => {}
                1 => costs.push("Clears 1 user mapping.".into()),
                n => costs.push(format!("Clears {n} user mappings.")),
            }
        }
        Ok(ProfileChange { to, name, costs })
    }

    /// Find a controller profile by the name of its file.
    fn listed_midi_profile(&self, id: &str) -> Result<MidiProfile> {
        let controllers = self.controllers();
        controllers.find(id).cloned().with_context(|| {
            let ids: Vec<&str> = controllers.profiles().map(|p| &*p.id).collect();
            format!("No MIDI profile '{id}'; use {}", ids.join(", "))
        })
    }

    fn use_listed_midi_profile(&mut self, profile: MidiProfile) -> Outcome {
        self.preferences_mut().listed_profile(profile.id);
        self.activate_midi_profile(None);
        self.maybe_persist_config();
        self.set_status(format!(
            "MIDI Profile → {} ({} bindings · feedback: {})",
            profile.name,
            profile.mappings.len(),
            profile.feedback.label()
        ));
        Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        }
    }

    /// Use the profile in a file from anywhere, now and in future sessions.
    fn use_midi_profile_file(&mut self, path: &Path) -> Result<Outcome> {
        let profile = self.io().load_midi_profile(path)?;
        self.set_status(format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            profile.name,
            profile.mappings.len()
        ));
        self.activate_midi_profile(Some(profile));
        self.preferences_mut().profile_path(path);
        self.maybe_persist_config();
        Ok(Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        })
    }
}
