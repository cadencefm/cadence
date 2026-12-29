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
    profile: MidiProfile,
    costs: Vec<String>,
}

impl ProfileChange {
    pub(crate) fn question(&self) -> String {
        let (name, costs) = (&self.profile.name, self.costs.join(" "));
        format!("Switch profile to {name}? {costs}")
    }
}

impl App {
    /// Change to another profile, asking first if that would lose anything.
    pub(crate) fn request_midi_profile(&mut self, to: ProfileChoice) -> Result<Outcome> {
        let change = self.plan_midi_profile_change(to)?;
        if change.costs.is_empty() {
            return Ok(self.change_midi_profile(change));
        }
        let status = format!("Confirm switch to {}", change.profile.name);
        self.open_confirm_overlay(ConfirmAction::ChangeMidiProfile(change));
        self.set_status(status);
        Ok(Outcome::default())
    }

    /// The musician agreed to `change`. Ask again if it has come to cost something else, such as
    /// a control learned while the question was open.
    pub(crate) fn confirm_midi_profile(&mut self, change: ProfileChange) -> Result<Outcome> {
        let now = self.plan_midi_profile_change(change.to.clone())?;
        if now.costs == change.costs {
            return Ok(self.change_midi_profile(now));
        }
        self.request_midi_profile(change.to)
    }

    fn change_midi_profile(&mut self, change: ProfileChange) -> Outcome {
        match change.to {
            ProfileChoice::Listed(_) => {
                self.preferences_mut().clear_mappings();
                self.use_listed_midi_profile(change.profile)
            }
            ProfileChoice::File(path) => {
                self.overlays_mut().take_file_hub();
                self.use_midi_profile_file(&path, change.profile)
            }
        }
    }

    /// A script says what it wants, so nothing is asked and learned controls stay on top.
    pub(crate) fn apply_set_midi_profile(&mut self, id: &str) -> Result<Outcome> {
        self.rescan_controllers();
        let profile = self.listed_midi_profile(id)?;
        Ok(self.use_listed_midi_profile(profile))
    }

    /// Go on using `profile` from the file it was just saved to, learned controls included.
    pub(crate) fn use_saved_midi_profile(&mut self, path: &Path, profile: MidiProfile) {
        // The file holds the learned controls now. A second copy in the settings would hide any
        // later change to the file.
        self.preferences_mut().clear_mappings();
        let owners = self.owners();
        owners.assets.rescan_controllers(owners.io, None);
        let place = |path: &Path| self.io().canonicalize(path).ok();
        let listed = self.controllers().file(&profile.id).and_then(place);
        if listed.is_some() && listed == place(path) {
            self.preferences_mut().listed_profile(profile.id);
            self.activate_midi_profile(None);
        } else {
            self.remember_midi_profile_file(path);
            self.activate_midi_profile(Some(profile));
        }
        self.maybe_persist_config();
    }

    /// Use the profile that the settings name.
    pub(crate) fn use_midi_profile_from_settings(&mut self) {
        self.activate_midi_profile(None);
        self.reread_custom_midi_profile();
        self.constrain_midi_rows();
    }

    /// What going back to Generic MIDI with nothing learned would lose.
    pub(crate) fn midi_profile_reset_costs(&mut self) -> Vec<String> {
        self.rescan_controllers();
        let lost = self.lost_midi_profile(self.controllers().generic());
        lost.into_iter().chain(self.learned_midi_cost()).collect()
    }

    fn plan_midi_profile_change(&mut self, to: ProfileChoice) -> Result<ProfileChange> {
        // Files may have come or gone since the last look.
        self.rescan_controllers();
        let (profile, listed) = match &to {
            ProfileChoice::Listed(id) => (self.listed_midi_profile(id)?, true),
            ProfileChoice::File(path) => (self.io().load_midi_profile(path)?, false),
        };
        let mut costs = Vec::from_iter(self.lost_midi_profile(&profile));
        if listed {
            if let Some(custom) = self.midi().custom_profile().filter(|_| costs.is_empty()) {
                costs.push(format!("Unloads custom profile '{}'.", custom.name));
            }
            // Another file goes underneath the learned controls. The list starts afresh.
            costs.extend(self.learned_midi_cost());
        }
        Ok(ProfileChange { to, profile, costs })
    }

    /// The profile in use, if no file holds the same any more and nor does `next`.
    fn lost_midi_profile(&self, next: &MidiProfile) -> Option<String> {
        let in_use = self.active_midi_profile();
        let why = if self.midi().custom_profile().is_some() {
            let unread = self.midi().custom_profile_error().is_some();
            unread.then_some("can't be read")
        } else {
            let gone = self.controllers().is_gone(&in_use.id);
            gone.then_some("is gone")
        }?;
        // Renamed or moved, it is still there under another name.
        let kept = next.does_the_same_as(&in_use) || self.controllers().holds(&in_use);
        (!kept).then(|| format!("Loses {}, whose file {why}.", in_use.name))
    }

    fn learned_midi_cost(&self) -> Option<String> {
        match self.config().midi_mappings.len() {
            0 => None,
            1 => Some("Clears 1 user mapping.".into()),
            n => Some(format!("Clears {n} user mappings.")),
        }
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
    fn use_midi_profile_file(&mut self, path: &Path, profile: MidiProfile) -> Outcome {
        self.set_status(format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            profile.name,
            profile.mappings.len()
        ));
        self.activate_midi_profile(Some(profile));
        self.remember_midi_profile_file(path);
        self.maybe_persist_config();
        Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        }
    }

    /// Name the file by its full path, since a later session may start in another folder.
    fn remember_midi_profile_file(&mut self, path: &Path) {
        let full = crate::host_io::canonical_location(self.io(), path);
        self.preferences_mut().profile_path(&full);
    }

    fn activate_midi_profile(&mut self, profile: Option<MidiProfile>) {
        self.capture_mut().activate_midi_profile(profile);
        self.constrain_midi_rows();
    }
}
