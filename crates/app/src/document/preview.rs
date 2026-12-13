//! Browser auditions are temporary projections. A concurrent command can try
//! the underlying song without closing a browser until the command succeeds.
use super::{sample_bindings_changed, App, AudiblePreview, Edit, Outcome};
use crate::state::{ActiveOverlay, ProjectBrowser};
use crate::{workspace::RackCheckpoint, AuditionCommand};
use anyhow::{Context, Result};

impl App {
    /// Both keyboard and pointer audition the top browser's selection.
    /// Resolve from the same original project on every selection.
    pub(crate) fn preview_browser_selection(&mut self) -> Result<Outcome> {
        let Some(browser) = self.overlays.top().and_then(ActiveOverlay::project_browser) else {
            return Ok(Outcome::default());
        };
        let (name, edit, rack) = match browser {
            ProjectBrowser::Preset(browser) => {
                let original = browser.session.checked_original(&self.doc)?;
                let selected = browser.selected_item();
                let edit = selected
                    .filter(|row| row.preset.patch != original.patch)
                    .map(|row| Edit::UpdateRackVoice {
                        id: browser.rack_id,
                        voice: row.preset.patch.clone(),
                    });
                (
                    selected.map(|row| row.name.clone()),
                    edit,
                    Some(original.rack_ui),
                )
            }
            ProjectBrowser::Groove(browser) => {
                let original = browser.session.checked_original(&self.doc)?;
                let selected = browser.selected_item();
                let edit = selected
                    .filter(|row| !original.matches(row.id))
                    .map(|row| self.groove_edit(browser.device_id, row.id))
                    .transpose()?;
                (selected.map(|row| row.name.clone()), edit, None)
            }
        };
        let is_original = edit.is_none();
        match self.publish_trial(edit, rack) {
            Ok(out) => {
                if let Some(name) = &name {
                    self.feedback.show(format!("Previewing '{name}'"));
                }
                self.overlays.record_preview(is_original, name);
                Ok(out)
            }
            Err(error) => {
                self.overlays.record_preview_error(format!("{error:#}"));
                self.feedback
                    .show(format!("Preview unavailable: {error:#}"));
                Ok(Outcome::default())
            }
        }
    }

    /// Prepare both scores before changing the graph, decoded samples or rack cursor.
    fn publish_trial(
        &mut self,
        edit: Option<Edit>,
        rack: Option<RackCheckpoint>,
    ) -> Result<Outcome> {
        let prepared = edit.map(|edit| self.doc.prepare(&[edit])).transpose()?;
        let next = prepared
            .as_ref()
            .map_or(self.doc.authored_project(), |trial| &trial.project);
        let patch = rack
            .map(|at| {
                next.voice_patch(at.rack())
                    .map(|patch| (at, patch))
                    .context("Preview rack missing")
            })
            .transpose()?;
        let samples_changed = sample_bindings_changed(self.doc.project(), next);
        let previous =
            self.session
                .switch_preview_window(&self.doc, next, rack.map(|at| at.rack()))?;
        if let Some((at, patch)) = patch {
            self.workspace.preview_rack_patch(at, patch);
        }
        let original = self.doc.preview.take().map(|trial| trial.original_samples);
        if let Some(prepared) = prepared {
            self.doc.preview = Some(Box::new(AudiblePreview {
                project: prepared.project,
                compiled: prepared.compiled,
                original_samples: original.unwrap_or_else(|| self.assets.resolved().clone()),
            }));
            if samples_changed {
                self.sync_loaded_samples();
            }
        } else if let Some(mut samples) = original {
            self.assets.swap_resolved(&mut samples);
        }
        Ok(Outcome {
            changed: true,
            samples_changed,
            audition: previous.had_voice().then_some(AuditionCommand::Stop),
            ..Outcome::default()
        })
    }

    pub(crate) fn cancel_active_preview_browser(&mut self) -> Result<Outcome> {
        self.on_authored_song(|_| Ok(Outcome::default()))
    }

    /// The browser stays off the stack for the whole operation, including
    /// nested commits. Only an accepted operation publishes the audio change.
    pub(crate) fn on_authored_song(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let Some(mut browser) = self.overlays.suspend_browser(&self.doc)? else {
            return operation(self);
        };
        let rack = browser.rack_view().map(|at| at.rack());
        let playback =
            match self
                .session
                .switch_preview_window(&self.doc, self.doc.authored_project(), rack)
            {
                Ok(playback) => playback,
                Err(error) => {
                    browser.resume(&mut self.overlays);
                    return Err(error);
                }
            };
        let revision = self.doc.revision();
        let mut trial = self.doc.preview.take();
        let samples_changed = trial.as_mut().is_some_and(|trial| {
            self.assets.swap_resolved(&mut trial.original_samples);
            sample_bindings_changed(&trial.project, self.doc.authored_project())
        });
        let cursor = browser
            .rack_view()
            .and_then(|at| self.workspace.swap_rack_preview(at));
        let feedback = self.feedback.suspend();
        self.feedback.show(browser.take_message());
        match operation(self) {
            Ok(mut out) => {
                out.changed = true;
                out.samples_changed |= samples_changed;
                if playback.had_voice() {
                    out.audition.get_or_insert(AuditionCommand::Stop);
                }
                Ok(out)
            }
            Err(error) => {
                // A published document or another audition ends the scope.
                if self.doc.revision() == revision && !self.overlays.is_preview_browser() {
                    if let Some(trial) = &mut trial {
                        self.assets.swap_resolved(&mut trial.original_samples);
                    }
                    self.doc.preview = trial;
                    if let Some(at) = cursor {
                        self.workspace.swap_rack_preview(at);
                    }
                    playback.restore(&mut self.session);
                    self.feedback.restore(feedback);
                    browser.resume(&mut self.overlays);
                }
                Err(error)
            }
        }
    }
}
