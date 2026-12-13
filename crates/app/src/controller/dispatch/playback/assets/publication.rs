//! Publication and replacement consent for standalone instruments and profiles.
use crate::confirmation::ApprovedReplacement;
use crate::drafts::WorkflowPlan;
use crate::file_hub::{ChosenFile, MidiProfileFile, RackPresetFile, SaveRow};
use crate::generation::Generation;
#[cfg(test)]
use crate::App;
use crate::{DurableDocument, FileHubTab, Hardware, HostIo, Id, OverlayStack, PersistenceStamp};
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

pub(in crate::controller::dispatch) enum Publication {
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
    ExplicitPreset {
        rack: Id,
        path: PathBuf,
    },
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
    pub(in crate::controller::dispatch) fn publish(
        self,
        document: DurableDocument<'_>,
        overlays: &OverlayStack,
        voice: Option<Id>,
        hardware: &Hardware,
        io: &dyn HostIo,
    ) -> Result<Publication> {
        let source = Source {
            document,
            overlays,
            voice,
            hardware,
        };
        let (save, authority) = match self {
            Self::ExplicitPreset { rack, path } => {
                (source.preset_save(rack, None, &path)?, Authority::Chosen)
            }
            Self::Preset(path) => (
                source.active_preset_save(&path)?,
                Authority::Proposed(Sheet::Hub),
            ),
            Self::Profile(path) => (source.profile_save(&path)?, Authority::Proposed(Sheet::Hub)),
            Self::ChosenPreset(file) => (
                source.active_preset_save(&file.into_path())?,
                Authority::Chosen,
            ),
            Self::ChosenProfile(file) => {
                (source.profile_save(&file.into_path())?, Authority::Chosen)
            }
            Self::Draft {
                rack,
                name,
                category,
            } => (
                source.draft_save(rack, &name, &category)?,
                Authority::Proposed(Sheet::Draft),
            ),
            Self::Replace(approval) => (
                source.replacement(approval.plan())?,
                Authority::Confirmed(approval),
            ),
        };
        save.publish(io, authority)
    }
}

/// Values used to rebuild an approved plan immediately before publication.
struct Source<'a> {
    document: DurableDocument<'a>,
    overlays: &'a OverlayStack,
    voice: Option<Id>,
    hardware: &'a Hardware,
}

impl Source<'_> {
    fn preset_save(&self, rack: Id, label: Option<(&str, &str)>, path: &Path) -> Result<Save> {
        let target = self.document.resolve_output_path(path)?;
        let snapshot = &self.document;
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
        let rack = self.voice.context("Select a Voice Rack to save a preset")?;
        self.preset_save(rack, None, path)
    }

    fn profile_save(&self, path: &Path) -> Result<Save> {
        let target = self.document.resolve_output_path(path)?;
        let profile = self
            .hardware
            .preferences()
            .profile_for_save(self.hardware.active_midi_profile());
        profile.validate()?;
        Ok(Save {
            requested: path.to_owned(),
            target,
            stamp: self.document.stamp(),
            content: Content::Profile {
                generation: self.hardware.preferences().midi_generation(),
                profile,
            },
        })
    }

    fn draft_save(&self, rack: Id, name: &str, category: &str) -> Result<Save> {
        let path = preset_destination(self.document.document().asset_base(), name);
        self.preset_save(rack, Some((name, category)), &path)
    }

    fn replacement(&self, approved: &PendingAsset) -> Result<Save> {
        let save = match approved.origin {
            Sheet::Hub => {
                let hub = self
                    .overlays
                    .file_hub()
                    .filter(|hub| hub.tab == FileHubTab::Save)
                    .context("Return to File Hub to review this destination")?;
                match (&approved.save.content, hub.save_row()) {
                    (Content::Preset { .. }, Some(SaveRow::Preset)) => self.active_preset_save(
                        hub.path_for(SaveRow::Preset, self.document.document()),
                    )?,
                    (Content::Profile { .. }, Some(SaveRow::MidiProfile)) => self.profile_save(
                        hub.path_for(SaveRow::MidiProfile, self.document.document()),
                    )?,
                    _ => bail!("Save selection changed. Review the destination again."),
                }
            }
            Sheet::Draft => {
                let draft = self.overlays.workflow().context("Preset draft closed")?;
                let WorkflowPlan::SavePreset {
                    rack,
                    name,
                    category,
                } = draft.plan(self.document.project())?
                else {
                    bail!("Preset draft changed");
                };
                self.draft_save(rack, &name, &category)?
            }
        };
        Ok(save)
    }
}

#[cfg(test)]
mod tests;
