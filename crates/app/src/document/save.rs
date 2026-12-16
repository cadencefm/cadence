//! Saving a copy leaves the session untouched. Adopting a new destination
//! changes the meaning of relative filenames for every reachable edit.
use super::*;
use cadence_core::assets::SampleRelocation;
use cadence_core::rack::ModuleSampleKey;

impl Document {
    fn record_saved_at(
        &mut self,
        project: Project,
        base: PathBuf,
        path: PathBuf,
        paths: &SampleRelocation,
    ) {
        if paths.changes_paths() {
            self.history.relocate_samples(paths);
            paths.apply_to_score(&mut self.compiled);
        }
        self.project = project;
        self.asset_base = base;
        self.save_path = DocumentPath::Native(path);
        self.saved = self.project.clone();
        self.saved_flags = self.flags.clone();
        self.history.break_coalesce();
    }
}

impl App {
    pub(crate) fn relativize_sample_locator(
        &self,
        key: ModuleSampleKey,
        locator: &str,
        parent: &Path,
    ) -> Option<String> {
        let loaded = match self.overlays.preview_document(&self.doc) {
            Some(base) => base.samples.get(&key).cloned(),
            None => self.rack_sample(key).map(|s| s.resolved_path.clone()),
        };
        self.saved_locator(locator, loaded, parent)
    }

    pub(super) fn saved_locator(
        &self,
        locator: &str,
        loaded: Option<PathBuf>,
        parent: &Path,
    ) -> Option<String> {
        let explicit = locator.starts_with("./") || locator.starts_with("../");
        let resolved = loaded
            .or_else(|| self.resolve_library_sample_path(locator))
            .or_else(|| explicit.then(|| self.doc.asset_base().join(locator)))?;
        let resolved = crate::host_io::canonical_location(self.io.as_ref(), &resolved);
        if !explicit
            && !resolved.starts_with(parent)
            && !resolved.starts_with(self.doc.asset_base())
        {
            if let Some(label) = self.assets.sample_label(&resolved) {
                // Project files take precedence over library labels. A
                // destination-local namesake must not replace the recording.
                if !self.io.is_file(&parent.join(&label))
                    && !self.io.is_file(&parent.join("samples").join(&label))
                {
                    return Some(label);
                }
            }
        }
        relative_path(parent, &resolved)
    }

    fn saved_project(&self, parent: &Path) -> (Project, SampleRelocation) {
        let source = self
            .overlays
            .preview_document(&self.doc)
            .map_or_else(|| self.doc.project(), |base| &base.project);
        let mut paths = SampleRelocation::default();
        paths.include(source, |key, locator| {
            self.relativize_sample_locator(key, locator, parent)
        });
        let mut saved = source.clone();
        paths.apply_to_project(&mut saved);
        (saved, paths)
    }

    /// Export a project copy without changing Quick Save or undo.
    pub fn save_project(&self, path: &Path) -> Result<()> {
        let parent = absolute_parent_with_io(self.io.as_ref(), path)?;
        let (saved, _) = self.saved_project(&parent);
        atomic_save_with_io(self.io.as_ref(), &saved, self.doc.flags(), path)
    }

    pub(crate) fn apply_save(&mut self, path: PathBuf) -> Result<Outcome> {
        let parent = absolute_parent_with_io(self.io.as_ref(), &path)?;
        let preview = self.cancel_active_preview_browser()?;
        let (saved, mut paths) = self.saved_project(&parent);
        let base_changed = parent != *self.doc.asset_base();
        let samples_changed = base_changed || paths.changes_paths();
        let takes = if samples_changed {
            // A sampler's active decoded buffer may not be the one used by
            // an older state. Resolve history against the original catalog.
            let resolve = |locator: &str| self.saved_locator(locator, None, &parent);
            self.doc.history.include_samples(&mut paths, resolve);
            Some(
                self.session
                    .prepare_take_move(self.io.as_ref(), &mut paths, resolve)?,
            )
        } else {
            None
        };
        paths.validate()?;
        atomic_save_with_io(self.io.as_ref(), &saved, self.doc.flags(), &path)?;
        self.doc
            .record_saved_at(saved, parent, path.clone(), &paths);
        if paths.changes_paths() {
            self.session.relocate_samples(&paths);
        }
        if let Some(prepared) = takes {
            self.session.finish_take_move(prepared);
        }
        if base_changed {
            self.refresh_catalogs(state::CatalogRefresh::Project);
        }
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.feedback.show(format!("Saved {}", path.display()));
        self.note_project_success(&path);
        let mut out = Outcome {
            samples_changed,
            ..Outcome::default()
        };
        out.merge(preview);
        Ok(out)
    }
}
