//! A preview holds the sounding graph apart from the authored revision.
use super::{sample_bindings_changed, AudiblePreview, Document, Edit, PreparedEdit, Project};
use crate::AssetCatalogs;
use anyhow::Result;

/// Only a transaction prepared against the authored graph may be auditioned.
pub(in crate::controller::dispatch::playback) struct PreparedTrial {
    edit: Option<PreparedEdit>,
    samples_changed: bool,
}

impl PreparedTrial {
    pub(in crate::controller::dispatch::playback) fn project<'a>(
        &'a self,
        document: &'a Document,
    ) -> &'a Project {
        self.edit
            .as_ref()
            .map_or_else(|| document.authored_project(), |edit| &edit.project)
    }

    pub(in crate::controller::dispatch::playback) fn publish(
        self,
        document: &mut Document,
        assets: &mut AssetCatalogs,
    ) -> bool {
        let original = document.preview.take().map(|trial| trial.original_samples);
        if let Some(edit) = self.edit {
            document.preview = Some(Box::new(AudiblePreview {
                project: edit.project,
                compiled: edit.compiled,
                original_samples: original.unwrap_or_else(|| assets.resolved().clone()),
            }));
        } else if let Some(mut samples) = original {
            assets.swap_resolved(&mut samples);
        }
        self.samples_changed
    }
}

/// While a command runs against the authored song, this owns the trial's
/// resolved samples. They can only be restored to the same revision.
pub(in crate::controller::dispatch::playback) struct SuspendedTrial {
    revision: u64,
    preview: Option<Box<AudiblePreview>>,
    samples_changed: bool,
}

impl SuspendedTrial {
    pub(in crate::controller::dispatch::playback) fn samples_changed(&self) -> bool {
        self.samples_changed
    }

    pub(in crate::controller::dispatch::playback) fn restore(
        mut self,
        document: &mut Document,
        assets: &mut AssetCatalogs,
    ) -> bool {
        if document.revision() != self.revision || document.preview.is_some() {
            return false;
        }
        if let Some(trial) = &mut self.preview {
            assets.swap_resolved(&mut trial.original_samples);
        }
        document.preview = self.preview;
        true
    }
}

impl Document {
    pub fn preview_active(&self) -> bool {
        self.preview.is_some()
    }

    pub(crate) fn authored_samples<'a>(
        &'a self,
        assets: &'a AssetCatalogs,
    ) -> &'a crate::controller::dispatch::playback::assets::ResolvedSamples {
        self.preview
            .as_ref()
            .map_or_else(|| assets.resolved(), |trial| &trial.original_samples)
    }

    pub(in crate::controller::dispatch::playback) fn prepare_trial(
        &self,
        edit: Option<Edit>,
    ) -> Result<PreparedTrial> {
        let edit = edit.map(|edit| self.prepare(&[edit])).transpose()?;
        let next = edit
            .as_ref()
            .map_or_else(|| self.authored_project(), |trial| &trial.project);
        let samples_changed = sample_bindings_changed(self.project(), next);
        Ok(PreparedTrial {
            edit,
            samples_changed,
        })
    }

    pub(in crate::controller::dispatch::playback) fn suspend_trial(
        &mut self,
        assets: &mut AssetCatalogs,
    ) -> SuspendedTrial {
        let mut preview = self.preview.take();
        let samples_changed = preview.as_mut().is_some_and(|trial| {
            assets.swap_resolved(&mut trial.original_samples);
            sample_bindings_changed(&trial.project, self.authored_project())
        });
        SuspendedTrial {
            revision: self.revision(),
            preview,
            samples_changed,
        }
    }
}
