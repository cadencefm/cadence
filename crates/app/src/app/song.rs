//! Every change to the song.
//!
//! An edit, an undo, a preview and a scheduled launch each have to agree with undo
//! history, playback and the take in progress. This module keeps them in step. It lends
//! the document to playback for mute and solo, and to a preview for a sound being tried
//! out. Installing an edit or recording a save stays private to [`crate::app`].
use super::*;
use crate::document::{sample_bindings_changed, CoalesceKey};
use crate::live_session::{LiveBatch, PreparedPlayback, Ride};
use crate::preview_browser::{PreviewDocument, ProjectPreview};
use cadence_core::assets::SampleRelocation;
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::timeline::Segment;

impl App {
    /// Install edits exactly as given. [`App::commit`] and [`App::commit_by_id`] decide
    /// first whether an edit belongs to one visit or continues from here, so callers outside
    /// this module start there.
    pub(super) fn commit_inner(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        coalesce_key: Option<(CoalesceKey, bool)>,
        live_boundary: Option<cadence_core::material::Boundary>,
        rides: Vec<Ride>,
    ) -> Result<Outcome> {
        // A concurrent editor command must branch from the last authored
        // document, never carry a transient patch into history or persistence.
        let preview = self.cancel_active_preview_browser()?;
        let prepared = self.doc.prepare(&edits)?;
        let next = prepared.project();
        let suspend =
            follow::material_changed(self.doc.project(), next) || follow::points_edited(&edits);
        if next == self.doc.project() {
            let mut out = preview;
            if !rides.is_empty() {
                out.changed |= self.session.apply_rides(&self.doc, rides)?;
            }
            self.doc.accept_unchanged(prepared);
            if suspend {
                self.suspend_follow();
            }
            self.set_status(label);
            return Ok(out);
        }
        let live =
            self.session
                .prepare_song(&self.doc, next, edits, live_boundary, &label, rides)?;
        if suspend {
            self.suspend_follow();
        }
        let previous = self.doc.project().clone();
        let samples_changed = sample_bindings_changed(&previous, next);
        self.doc
            .record_edit(prepared, self.workspace.selection(), coalesce_key);
        self.session.publish(live);
        self.workspace.rebind_tiles(&previous, self.doc.project());
        self.refresh_removal_question();
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.normalize_focus();
        self.set_status(label);
        let mut out = Outcome {
            changed: true,
            samples_changed,
            ..Outcome::default()
        };
        out.merge(preview);
        self.validate_active_audition(&mut out)?;
        Ok(out)
    }

    pub(crate) fn grow_active_keeps(&mut self) -> Result<bool> {
        let Some(extension) = self.session.plan_growth(&self.doc)? else {
            return Ok(false);
        };
        let (edit, edits, next) = self.doc.prepare_extension(extension)?;
        let live = self
            .session
            .prepare_growth(&self.doc, edit.project(), edits)?;
        self.doc.break_coalesce();
        self.doc.install(edit);
        self.session.publish(live);
        self.session.begin_growth(next);
        self.refresh_removal_question();
        Ok(true)
    }

    fn refresh_removal_question(&mut self) {
        if let Some(pending) = self.overlays.pending_removal_mut() {
            pending.song_changed(self.doc.project());
        }
    }

    /// Undo or redo one transaction.
    pub(crate) fn step_history(&mut self, step: HistoryStep) -> Result<Outcome> {
        let mut preview = self.cancel_active_preview_browser()?;
        let Some(target) = self.doc.peek_step(step) else {
            self.set_status(match step {
                HistoryStep::Undo => "Nothing to undo",
                HistoryStep::Redo => "Nothing to redo",
            });
            return Ok(preview);
        };
        let score = self.doc.prepare_history(target)?;
        let selection = self.workspace.selection();
        let previous = self.doc.project().clone();
        let edits = cadence_core::take::diff_project_edits(&previous, target);
        let live =
            self.session
                .prepare_song(&self.doc, target, edits, None, "Undo/redo", Vec::new())?;
        let restored = self.doc.apply_step(step, selection, score)?;
        self.session.publish(live);
        self.session.end_growth();
        self.capture.record_midi_step(None);
        if follow::material_changed(&previous, self.doc.project()) {
            self.suspend_follow();
        }
        let samples_changed = sample_bindings_changed(&previous, self.doc.project());
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.workspace.rebind_tiles(&previous, self.doc.project());
        self.refresh_removal_question();
        self.sync_selection_from_focused_tile();
        let restored_focus = restored.is_some_and(|saved| {
            self.workspace
                .restore_history_selection(saved, self.doc.project(), &previous, step)
        });
        self.normalize_focus();
        if !restored_focus && self.arrange_canvas_focused() && self.selected_lane().is_some() {
            self.select_at_cursor();
        }
        let mut out = self.release_held();
        out.changed = true;
        out.samples_changed = samples_changed;
        self.set_status(match step {
            HistoryStep::Undo => "Undid one musical transaction",
            HistoryStep::Redo => "Redid one musical transaction",
        });
        self.validate_active_audition(&mut out)?;
        preview.merge(out);
        Ok(preview)
    }

    /// Recovery is an edit within the open document and can be undone.
    pub fn restore_recovered_snapshot(&mut self, project: Project, flags: LiveFlags) -> Result<()> {
        let prepared = self.doc.prepare_snapshot(&project, flags)?;
        let live = self
            .session
            .prepare_recovery(&self.doc, &project, prepared.flags())?;
        self.workspace.rebind_tiles(self.doc.project(), &project);
        self.doc.install_recovery(project, prepared);
        self.session.publish(live);
        self.refresh_removal_question();
        self.session.end_growth();
        self.session.clear_staging();
        self.sync_loaded_samples();
        self.normalize_focus();
        if self.arrange_canvas_focused() && self.selected_lane().is_some() {
            self.select_at_cursor();
        }
        self.set_status("Recovered unsaved changes · Save to keep or undo to revert");
        Ok(())
    }

    pub(crate) fn replace_document(
        &mut self,
        project: Project,
        flags: LiveFlags,
        base: PathBuf,
        path: DocumentPath,
    ) -> Result<Outcome> {
        let next = self.doc.replacement(project, flags, base, path)?;
        let live = self.session.prepare_new_document(&next)?;
        let take_paths = if self.doc.asset_base() != next.asset_base() {
            Some(self.session.retained_take_paths(|locator| {
                self.saved_locator(locator, None, next.asset_base())
            })?)
        } else {
            None
        };
        let cancel = self.finish_document_capture()?;
        if let Some(paths) = take_paths {
            self.session.relocate_retained_take(paths);
        }
        self.doc = next;
        let mut out = self.reset_session_for_document(live);
        out.merge(cancel);
        self.set_status(if self.doc.is_untitled() {
            "New material workspace"
        } else {
            "Opened retained definitions and relationships"
        });
        Ok(out)
    }

    fn finish_document_capture(&mut self) -> Result<Outcome> {
        self.finish_active_take()?;
        if self.capture.recording().is_active() {
            self.cancel_audio_recording()
        } else {
            Ok(Outcome::default())
        }
    }

    fn reset_session_for_document(&mut self, live: PreparedPlayback) -> Outcome {
        self.session.reset_document_context(live);
        self.workspace.reset_for_document(self.doc.project());
        self.end_pointer_drag();
        self.refresh_catalogs(state::CatalogRefresh::Project);
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        self.dismiss_transient_modals();
        self.input.reset_document_context();
        self.normalize_focus();
        self.select_at_cursor();
        let mut out = self.release_all_notes();
        out.changed = true;
        out.samples_changed = true;
        out.project_boundary = true;
        out.merge(self.stop_preview_audition_silent());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }

    /// Give the next edit an undo step of its own.
    pub(crate) fn break_coalesce(&mut self) {
        self.doc.break_coalesce();
    }

    /// Launch or change something at a musical boundary. The id names the change while it
    /// waits, and is absent once it has already landed.
    pub(crate) fn schedule(&mut self, batch: LiveBatch) -> Result<Option<u64>> {
        self.session.schedule(&mut self.doc, batch)
    }

    /// Move the song to `segment` when its boundary arrives.
    pub(crate) fn schedule_jump(&mut self, segment: Segment, label: String) -> Result<Option<u64>> {
        self.session.schedule_jump(&mut self.doc, segment, label)
    }

    /// Withdraw the latest scheduled change, or `all` of them, and name what was withdrawn.
    pub(crate) fn withdraw_scheduled(&mut self, all: bool) -> Result<Option<Vec<String>>> {
        self.session.cancel_pending(&mut self.doc, all)
    }

    /// Return to the song as written, at its start.
    pub(crate) fn rewind_song(&mut self) -> Result<Option<anyhow::Error>> {
        self.session.rewind_song(&mut self.doc, &self.io)
    }

    /// Point the song, and the take in progress, at the files a save has just written.
    pub(super) fn record_save(
        &mut self,
        saved: Project,
        folder: PathBuf,
        path: PathBuf,
        paths: &SampleRelocation,
    ) {
        self.doc.record_saved_at(saved, folder, path, paths);
        if paths.changes_paths() {
            self.session.relocate_samples(paths);
        }
    }

    /// Hear `patch` on a rack without editing the song.
    pub(crate) fn preview_rack_voice(
        &mut self,
        base: &PreviewDocument,
        rack: Id,
        patch: RackPatch,
    ) -> Result<()> {
        self.doc
            .preview_rack_voice_from(&base.project, &base.flags, &base.compiled, rack, patch)
    }

    /// Hear a groove on a filter without editing the song.
    pub(crate) fn preview_filter_groove(
        &mut self,
        base: &PreviewDocument,
        device: Id,
        groove: u8,
    ) -> Result<()> {
        self.doc.preview_filter_groove_from(
            &base.project,
            &base.flags,
            &base.compiled,
            device,
            groove,
        )
    }

    /// Hear the song as it was when `preview` began, and keep previewing.
    pub(crate) fn restore_preview<T: Clone>(&mut self, preview: &ProjectPreview<T>) -> Result<()> {
        preview.restore_into(&mut self.doc)
    }

    /// End `preview` with the song as it was, returning the view state it began with.
    pub(crate) fn end_preview<T: Clone>(&mut self, preview: ProjectPreview<T>) -> Result<T> {
        preview.consume_restore_into(&mut self.doc)
    }

    /// Publish one compiled bank to the document and the live mixer together.
    pub fn set_filter_grooves(&mut self, catalog: FilterGrooveCatalog) {
        let bank = self.assets.install_grooves(catalog);
        self.doc.set_filter_grooves_bank(Arc::clone(&bank));
        self.session.set_filter_grooves(bank);
    }
}
