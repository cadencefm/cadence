//! Publication and replacement consent for standalone instruments and profiles.
use crate::confirmation::{ApprovedReplacement, ConfirmAction};
use crate::drafts::WorkflowPlan;
use crate::file_hub::{ChosenFile, MidiProfileFile, RackPresetFile, SaveRow};
use crate::generation::Generation;
use crate::{App, FileHubTab, HostIo, Id, Outcome, PersistenceStamp};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::midi_map::{MidiProfile, MAX_MIDI_PROFILE_BYTES};
use cadence_core::presets::{RackPreset, MAX_PRESET_BYTES};
use cadence_core::store::WriteMode;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// SavePreset and File Hub offer the same default destination for a named rack.
pub(crate) fn preset_destination(base: &Path, name: &str) -> PathBuf {
    let slug = crate::slugify(name, "rack", None);
    base.join("presets").join(format!("{slug}.preset.json"))
}

#[derive(Debug, PartialEq)]
enum Content {
    Preset {
        rack: Id,
        preset: RackPreset,
    },
    Profile {
        generation: Generation,
        profile: MidiProfile,
    },
}

#[derive(Debug, PartialEq)]
struct Save {
    requested: PathBuf,
    target: PathBuf,
    stamp: PersistenceStamp,
    content: Content,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sheet {
    Hub,
    Draft,
}

#[derive(Debug, PartialEq)]
enum Previous {
    Bytes(Vec<u8>),
    Preset(RackPreset),
    Profile(MidiProfile),
}

#[derive(Debug, PartialEq)]
pub(crate) struct PendingAsset {
    origin: Sheet,
    save: Save,
    previous: Previous,
}

impl PendingAsset {
    pub(crate) fn prompt(&self) -> (&'static str, String) {
        let (title, name) = match &self.save.content {
            Content::Preset { preset, .. } => ("REPLACE RACK PRESET FILE", &preset.name),
            Content::Profile { profile, .. } => ("REPLACE MIDI PROFILE FILE", &profile.name),
        };
        let target = &self.save.target;
        let file = target.file_name().unwrap_or_default().to_string_lossy();
        let folder = target.parent().unwrap_or(target).display();
        (
            title,
            format!("Replace {file}?\nFolder: {folder}\nCannot undo · writing '{name}'"),
        )
    }
}

enum Authority {
    /// An explicitly addressed host action or a completed native Save dialog.
    Chosen,
    Proposed(Sheet),
    Confirmed(ApprovedReplacement<PendingAsset>),
}

enum Publication {
    Confirm(Arc<PendingAsset>),
    Preset {
        name: String,
        target: PathBuf,
        finished_draft: bool,
    },
    Profile {
        profile: MidiProfile,
        target: PathBuf,
    },
}

impl Save {
    fn previous(&self, io: &dyn HostIo) -> Result<Previous> {
        let limit = match self.content {
            Content::Preset { .. } => MAX_PRESET_BYTES,
            Content::Profile { .. } => MAX_MIDI_PROFILE_BYTES,
        };
        // A domain-only host can keep typed fixtures without serializing bytes.
        match io.read_bounded(&self.target, limit) {
            Ok(bytes) => Ok(Previous::Bytes(bytes)),
            Err(error) => match self.content {
                Content::Preset { .. } => io.load_preset(&self.target).map(Previous::Preset),
                Content::Profile { .. } => {
                    io.load_midi_profile(&self.target).map(Previous::Profile)
                }
            }
            .map_err(|_| error),
        }
    }

    fn publish(self, io: &dyn HostIo, authority: Authority) -> Result<Publication> {
        let exists = io.exists(&self.target);
        ensure!(
            !exists || io.is_file(&self.target),
            "Choose a regular output file"
        );
        let (mode, origin) = match authority {
            Authority::Chosen if exists => (WriteMode::Replace, None),
            Authority::Chosen => (WriteMode::CreateNew, None),
            Authority::Proposed(origin) if exists => {
                let previous = self.previous(io)?;
                return Ok(Publication::Confirm(Arc::new(PendingAsset {
                    origin,
                    save: self,
                    previous,
                })));
            }
            Authority::Proposed(origin) => (WriteMode::CreateNew, Some(origin)),
            Authority::Confirmed(approval) => {
                let pending = approval.plan();
                ensure!(
                    pending.save == self,
                    "The source or destination changed. Review the save again."
                );
                ensure!(
                    exists && self.previous(io)? == pending.previous,
                    "The destination changed. Review the save again."
                );
                (WriteMode::Replace, Some(pending.origin))
            }
        };
        let target = self.target;
        let message = || format!("Saving {}", target.display());
        match self.content {
            Content::Preset { preset, .. } => {
                io.save_preset(&target, &preset, mode)
                    .with_context(message)?;
                Ok(Publication::Preset {
                    name: preset.name,
                    target,
                    finished_draft: origin == Some(Sheet::Draft),
                })
            }
            Content::Profile { profile, .. } => {
                io.save_midi_profile(&target, &profile, mode)
                    .with_context(message)?;
                Ok(Publication::Profile { profile, target })
            }
        }
    }
}

/// Editor writes retain the authority of the surface that requested them.
pub(crate) enum AssetSave {
    Preset(PathBuf),
    Profile(PathBuf),
    ChosenPreset(ChosenFile<RackPresetFile>),
    ChosenProfile(ChosenFile<MidiProfileFile>),
    Draft {
        rack: Id,
        name: String,
        category: String,
    },
    Replace(ApprovedReplacement<PendingAsset>),
}

impl AssetSave {
    pub(in crate::controller::dispatch) fn execute(self, app: &mut App) -> Result<Outcome> {
        let (save, authority) = match self {
            Self::Preset(path) => (
                app.active_preset_save(&path)?,
                Authority::Proposed(Sheet::Hub),
            ),
            Self::Profile(path) => (app.profile_save(&path)?, Authority::Proposed(Sheet::Hub)),
            Self::ChosenPreset(file) => (
                app.active_preset_save(&file.into_path())?,
                Authority::Chosen,
            ),
            Self::ChosenProfile(file) => (app.profile_save(&file.into_path())?, Authority::Chosen),
            Self::Draft {
                rack,
                name,
                category,
            } => (
                app.draft_save(rack, &name, &category)?,
                Authority::Proposed(Sheet::Draft),
            ),
            Self::Replace(approval) => return app.replace_asset(approval),
        };
        app.publish_asset(save, authority)
    }
}

impl App {
    /// Resolve an asset or render destination without granting permission to replace it.
    /// The final name belongs to the output. A link at that name is never followed.
    pub fn resolve_output_path(&self, requested: &Path) -> Result<PathBuf> {
        self.host_io()
            .resolve_output_path(requested, self.document().current_save_path())
    }

    fn preset_save(&self, rack: Id, label: Option<(&str, &str)>, path: &Path) -> Result<Save> {
        let target = self.resolve_output_path(path)?;
        let snapshot = self.durable_document();
        let preset = snapshot.rack_preset(
            rack,
            label,
            target.parent().context("Preset directory missing")?,
        )?;
        Ok(Save {
            requested: path.to_owned(),
            target,
            stamp: snapshot.stamp(),
            content: Content::Preset { rack, preset },
        })
    }

    fn active_preset_save(&self, path: &Path) -> Result<Save> {
        let rack = self
            .active_voice_rack_id()
            .context("Select a Voice Rack to save a preset")?;
        self.preset_save(rack, None, path)
    }

    fn profile_save(&self, path: &Path) -> Result<Save> {
        let target = self.resolve_output_path(path)?;
        let profile = self
            .preferences()
            .profile_for_save(self.active_midi_profile());
        profile.validate()?;
        Ok(Save {
            requested: path.to_owned(),
            target,
            stamp: self.durable_document().stamp(),
            content: Content::Profile {
                generation: self.preferences().midi_generation(),
                profile,
            },
        })
    }

    fn draft_save(&self, rack: Id, name: &str, category: &str) -> Result<Save> {
        let path = preset_destination(self.document().asset_base(), name);
        self.preset_save(rack, Some((name, category)), &path)
    }

    pub(in crate::controller::dispatch) fn apply_save_preset(
        &mut self,
        rack: Id,
        path: PathBuf,
    ) -> Result<Outcome> {
        self.publish_asset(self.preset_save(rack, None, &path)?, Authority::Chosen)
    }

    fn replace_asset(&mut self, approved: ApprovedReplacement<PendingAsset>) -> Result<Outcome> {
        let save = match approved.plan().origin {
            Sheet::Hub => {
                let hub = self
                    .overlays()
                    .file_hub()
                    .filter(|hub| hub.tab == FileHubTab::Save)
                    .context("Return to File Hub to review this destination")?;
                match (&approved.plan().save.content, hub.save_row()) {
                    (Content::Preset { .. }, Some(SaveRow::Preset)) => {
                        self.active_preset_save(hub.path_for(SaveRow::Preset, self.document()))?
                    }
                    (Content::Profile { .. }, Some(SaveRow::MidiProfile)) => {
                        self.profile_save(hub.path_for(SaveRow::MidiProfile, self.document()))?
                    }
                    _ => bail!("Save selection changed. Review the destination again."),
                }
            }
            Sheet::Draft => {
                let draft = self.overlays().workflow().context("Preset draft closed")?;
                let WorkflowPlan::SavePreset {
                    rack,
                    name,
                    category,
                } = draft.plan(self.durable_document().project())?
                else {
                    bail!("Preset draft changed");
                };
                self.draft_save(rack, &name, &category)?
            }
        };
        self.publish_asset(save, Authority::Confirmed(approved))
    }

    fn publish_asset(&mut self, save: Save, authority: Authority) -> Result<Outcome> {
        match save.publish(self.host_io(), authority)? {
            Publication::Confirm(plan) => {
                self.open_confirm_overlay(ConfirmAction::ReplaceAsset(plan))
            }
            Publication::Preset {
                name,
                target,
                finished_draft,
            } => {
                self.preset_saved();
                let mut message = format!("Saved Rack preset '{name}' → {}", target.display());
                let outcome = if finished_draft {
                    self.finish_saved_preset(&mut message)
                } else {
                    Outcome::default()
                };
                self.set_status(message);
                return Ok(outcome);
            }
            Publication::Profile { profile, target } => {
                let message = self.install_midi_profile(
                    profile,
                    &target,
                    format!("Saved MIDI profile → {}", target.display()),
                );
                self.set_status(message);
            }
        }
        Ok(Outcome::default())
    }
}

#[cfg(test)]
mod tests;
