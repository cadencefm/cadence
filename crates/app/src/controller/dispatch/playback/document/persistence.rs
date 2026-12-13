//! Authored state, portable media locators and project write authority.
use super::{absolute_parent_with_io, relative_path, sample_bindings_changed, Document};
use crate::confirmation::AfterProjectSave;
use crate::generation::Generation;
use crate::state::ResolvedSamples;
use crate::{App, AssetCatalogs, ConfirmAction, FileHubTab, HostIo, LiveFlags, Outcome, Project};
use anyhow::{ensure, Context, Result};
use cadence_core::assets::PortableBundle;
use cadence_core::rack::ModuleSampleKey;
use cadence_core::store::WriteMode;
use std::path::{Path, PathBuf};

/// A suggested location participates in resource discovery but grants no overwrite authority.
#[derive(Clone, Debug)]
pub enum DocumentPath {
    Suggested(PathBuf),
    Opened(PathBuf),
}

impl DocumentPath {
    pub fn path(&self) -> &PathBuf {
        match self {
            Self::Suggested(path) | Self::Opened(path) => path,
        }
    }
}

/// Opaque identity of one durable state, including live flags outside undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistenceStamp {
    document: Generation,
    media: Generation,
}

/// Last loaded or saved contents. Undo can cross a document boundary, so an
/// identical graph from another file still needs a deliberate save.
pub(super) struct SavePoint {
    identity: u64,
    project: Project,
    flags: LiveFlags,
    asset_base: PathBuf,
}

impl SavePoint {
    pub(super) fn new(identity: u64, project: &Project, flags: &LiveFlags, base: &Path) -> Self {
        Self {
            identity,
            project: project.clone(),
            flags: flags.clone(),
            asset_base: base.to_owned(),
        }
    }
}

impl Document {
    /// Ordinary Save, the suggested path and an edited path all pass through
    /// the same authority decision. A new file is claimed only on publication.
    fn save_plan(&self, io: &dyn HostIo, request: SaveRequest) -> Result<SavePlan> {
        let (path, mode, after) = match request {
            SaveRequest::Current(after) => match self.current_save_path() {
                None => return Ok(SavePlan::Choose(after)),
                Some(path) => (
                    path.to_owned(),
                    WriteMode::Replace,
                    AfterSave::Direct(after),
                ),
            },
            SaveRequest::Hub(path) => {
                ensure!(
                    path.file_name().is_some() && !io.is_dir(&path),
                    "Choose a project filename"
                );
                let mode = if self.current_save_path() == Some(path.as_path()) {
                    WriteMode::Replace
                } else if io.exists(&path) {
                    return Ok(SavePlan::Confirm(path));
                } else {
                    WriteMode::CreateNew
                };
                (path, mode, AfterSave::Hub)
            }
            SaveRequest::Approved(path) => (path, WriteMode::Replace, AfterSave::Hub),
            SaveRequest::Explicit(path) => (path, WriteMode::Replace, AfterSave::Direct(None)),
        };
        Ok(SavePlan::Write { path, mode, after })
    }

    /// The path used for resource discovery and session identity.
    pub fn save_path(&self) -> &PathBuf {
        self.destination.path()
    }

    /// Only a native open or a successful explicit save authorizes quick Save.
    pub fn current_save_path(&self) -> Option<&Path> {
        match &self.destination {
            DocumentPath::Opened(path) => Some(path),
            DocumentPath::Suggested(_) => None,
        }
    }

    pub fn is_untitled(&self) -> bool {
        self.current_save_path().is_none()
    }

    pub(crate) fn suggested_save_path(&self) -> PathBuf {
        self.current_save_path().map_or_else(
            || {
                let slug = crate::slugify(&self.project.title, "cadence-song", None);
                self.asset_base.join(format!("{slug}.json"))
            },
            Path::to_path_buf,
        )
    }

    pub fn dirty(&self) -> bool {
        let saved = &self.save_point;
        self.identity != saved.identity
            || self.flags != saved.flags
            || self.asset_base != saved.asset_base
            || self.project != saved.project
    }

    fn acknowledge_save(&mut self, written: WrittenDocument) -> SaveChanges {
        let changes = SaveChanges {
            base: written.parent != self.asset_base,
            samples: written.rebased_score.is_some(),
        };
        if let Some(score) = written.rebased_score {
            self.compiled = score;
        }
        self.project = written.project;
        self.asset_base = written.parent;
        self.destination = DocumentPath::Opened(written.path);
        self.save_point =
            SavePoint::new(self.identity, &self.project, &self.flags, &self.asset_base);
        self.persistence_stamp.invalidate();
        changes
    }
}

/// A single read of the authored graph and its associated media. Live controls
/// remain durable while the graph in the browser changes independently.
pub struct DurableDocument<'a> {
    document: &'a Document,
    assets: &'a AssetCatalogs,
    io: &'a dyn HostIo,
}

impl<'a> DurableDocument<'a> {
    pub fn project(&self) -> &'a Project {
        &self.document.project
    }
    pub fn flags(&self) -> &'a LiveFlags {
        self.document.flags()
    }
    pub fn revision(&self) -> u64 {
        self.document.revision()
    }
    pub fn dirty(&self) -> bool {
        self.document.dirty()
    }
    pub fn stamp(&self) -> PersistenceStamp {
        PersistenceStamp {
            document: self.document.persistence_stamp.clone(),
            media: self.samples().generation(),
        }
    }
    pub fn preview_active(&self) -> bool {
        self.document.preview.is_some()
    }
    pub fn asset_base(&self) -> &'a Path {
        self.document.asset_base()
    }

    fn samples(&self) -> &'a ResolvedSamples {
        self.document
            .preview
            .as_ref()
            .map_or(self.assets.resolved(), |trial| &trial.original_samples)
    }

    pub(crate) fn portable_bundle(&self) -> Result<PortableBundle> {
        PortableBundle::prepare(self.project(), self.flags(), |key, locator| {
            self.resolved_sample(key, locator)
                .filter(|path| self.io.is_file(path))
        })
    }

    pub fn score(&self) -> &'a cadence_core::score::ScoreWindow {
        &self.document.compiled
    }

    pub fn sample_bank(&self) -> cadence_core::runtime::SampleBank {
        self.samples().bank()
    }

    pub fn sample_issues(&self) -> &'a [cadence_core::assets::SampleIssue] {
        self.samples().issues()
    }

    pub fn ensure_samples_ready(&self) -> Result<()> {
        self.samples().ensure_ready(self.score())
    }

    fn resolved_sample(&self, key: ModuleSampleKey, locator: &str) -> Option<PathBuf> {
        let path = self
            .samples()
            .sample(key)
            .map(|s| s.resolved_path.clone())
            .or_else(|| self.assets.resolve_sample_path(self.io, locator))
            .or_else(|| explicit_relative(locator).then(|| self.asset_base().join(locator)))?;
        Some(crate::host_io::canonical_or_pending(self.io, &path))
    }

    pub(crate) fn relativize_sample_locator(
        &self,
        key: ModuleSampleKey,
        locator: &str,
        parent: &Path,
    ) -> Option<String> {
        let resolved = self.resolved_sample(key, locator)?;
        if !explicit_relative(locator) && !resolved.starts_with(parent) {
            if let Some(label) = self.assets.sample_label(&resolved) {
                return Some(label);
            }
        }
        relative_path(parent, &resolved)
    }

    /// Recovery can reopen with a different project and library. Anchor resolved
    /// media to the session location even when the original used catalog labels.
    pub fn recovery_project(&self, path: &Path) -> Result<Project> {
        let parent = absolute_parent_with_io(self.io, path)?;
        Ok(self
            .project()
            .clone()
            .remap_sample_locators(|key, locator| {
                relative_path(&parent, &self.resolved_sample(key, locator)?)
            }))
    }

    fn write(&self, path: &Path, mode: WriteMode) -> Result<WrittenDocument> {
        let target = self.io.resolve_output_path(path, None)?;
        let parent = target
            .parent()
            .context("Missing project directory")?
            .to_owned();
        let mode = if self.io.exists(&target) {
            mode
        } else {
            WriteMode::CreateNew
        };
        let project = self
            .project()
            .clone()
            .remap_sample_locators(|key, locator| {
                self.relativize_sample_locator(key, locator, &parent)
            });
        project.validate()?;
        let rebased_score = sample_bindings_changed(self.project(), &project)
            .then(|| self.document.compile_candidate(&project))
            .transpose()?;
        self.io
            .save_document(&target, &project, self.flags(), mode)?;
        Ok(WrittenDocument {
            project,
            rebased_score,
            parent,
            path: path.to_owned(),
        })
    }
}

fn explicit_relative(path: &str) -> bool {
    path.starts_with("./") || path.starts_with("../")
}

struct WrittenDocument {
    project: Project,
    rebased_score: Option<cadence_core::score::ScoreWindow>,
    parent: PathBuf,
    path: PathBuf,
}

enum SaveRequest {
    Current(Option<AfterProjectSave>),
    Hub(PathBuf),
    Approved(PathBuf),
    Explicit(PathBuf),
}

enum AfterSave {
    Direct(Option<AfterProjectSave>),
    Hub,
}

enum SavePlan {
    Choose(Option<AfterProjectSave>),
    Confirm(PathBuf),
    Write {
        path: PathBuf,
        mode: WriteMode,
        after: AfterSave,
    },
}

struct SaveChanges {
    base: bool,
    samples: bool,
}

impl App {
    /// Session snapshots carry explicit sample paths relative to the recovery
    /// file. A recovered project may have originated in another directory.
    pub fn restore_session_document(
        &mut self,
        project: Project,
        flags: LiveFlags,
        path: &Path,
    ) -> Result<()> {
        let parent = absolute_parent_with_io(self.io.as_ref(), path)?;
        let project = project.remap_sample_locators(|_, locator| {
            if !explicit_relative(locator) {
                return None;
            }
            let path = parent.join(locator);
            let path = crate::host_io::canonical_or_pending(self.io.as_ref(), &path);
            relative_path(self.playback.doc.asset_base(), &path)
        });
        self.restore_recovered_snapshot(project, flags)?;
        Ok(())
    }

    pub(crate) fn request_save(&mut self, after: Option<AfterProjectSave>) -> Result<Outcome> {
        self.save_document(SaveRequest::Current(after))
    }

    pub(crate) fn request_save_to(&mut self, path: PathBuf) -> Result<Outcome> {
        self.save_document(SaveRequest::Hub(path))
    }

    pub(crate) fn save_chosen_project(
        &mut self,
        chosen: crate::file_hub::ChosenFile<crate::file_hub::ProjectFile>,
    ) -> Result<Outcome> {
        self.save_document(SaveRequest::Approved(chosen.into_path()))
    }

    pub(crate) fn save_confirmed_project(
        &mut self,
        approved: crate::confirmation::ApprovedReplacement<PathBuf>,
    ) -> Result<Outcome> {
        self.save_document(SaveRequest::Approved(approved.plan().clone()))
    }

    /// Explicitly addressed host saves never consume a sheet's continuation.
    pub(in crate::controller::dispatch) fn apply_save(&mut self, path: PathBuf) -> Result<Outcome> {
        self.save_document(SaveRequest::Explicit(path))
    }

    fn save_document(&mut self, request: SaveRequest) -> Result<Outcome> {
        match self.playback.doc.save_plan(self.io.as_ref(), request)? {
            SavePlan::Choose(after) => {
                if let Some(action) = after {
                    let hub = crate::file_hub::FileHubState::project_save(self, action);
                    self.open_sheet_overlay(crate::state::ActiveOverlay::FileHub(Box::new(hub)));
                    self.set_status("Choose a save path before continuing");
                } else {
                    return self.apply(crate::FileHubTarget::Tab(FileHubTab::Save));
                }
                Ok(Outcome::default())
            }
            SavePlan::Confirm(path) => {
                self.open_confirm_overlay(ConfirmAction::ReplaceProject(
                    path,
                    self.durable_document().stamp(),
                ));
                Ok(Outcome::default())
            }
            SavePlan::Write { path, mode, after } => {
                if absolute_parent_with_io(self.io.as_ref(), &path)?
                    != *self.playback.doc.asset_base()
                {
                    self.recording().require_released()?;
                }
                let mut out = self.on_authored_song(|app| {
                    let written = app.durable_document().write(&path, mode)?;
                    let change = app.playback.doc.acknowledge_save(written);
                    if change.base {
                        app.refresh_catalogs(crate::state::CatalogRefresh::Project);
                    }
                    let samples_changed = change.base || change.samples;
                    if samples_changed {
                        app.sync_loaded_samples();
                    }
                    app.set_status(format!("Saved {}", path.display()));
                    app.note_project_success(&path);
                    Ok(Outcome {
                        samples_changed,
                        ..Outcome::default()
                    })
                })?;
                let next = match after {
                    AfterSave::Hub => self.resume_saved_hub(),
                    AfterSave::Direct(action) => action,
                };
                if let Some(action) = next {
                    match self.resume_after_project_save(action) {
                        Ok(next) => out.merge(next),
                        Err(error) => self
                            .feedback
                            .append(&format!(" · Could not continue: {error:#}")),
                    }
                }
                Ok(out)
            }
        }
    }

    pub fn durable_document(&self) -> DurableDocument<'_> {
        DurableDocument {
            document: &self.playback.doc,
            assets: &self.assets,
            io: self.io.as_ref(),
        }
    }

    /// Write an explicit copy without adopting its path or closing an audition.
    pub fn save_project(&self, path: &Path) -> Result<()> {
        self.durable_document()
            .write(path, WriteMode::Replace)
            .map(drop)
    }
}
