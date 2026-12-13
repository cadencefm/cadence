//! Authored state, portable media locators and project write authority.
mod groove;
use super::super::assets::ResolvedSamples;
use super::{absolute_parent_with_io, relative_path, sample_bindings_changed, Document};
use crate::confirmation::AfterProjectSave;
use crate::generation::Generation;
use crate::{AssetCatalogs, HostIo, LiveFlags, Project};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::PortableBundle;
use cadence_core::rack::ModuleSampleKey;
use cadence_core::sampler::GeneratedSample;
use cadence_core::store::{FileIdentity, WriteMode};
pub(crate) use groove::{GrooveExport, GrooveSave};
pub(in crate::controller::dispatch) use groove::{GrooveRequest, GrooveResult};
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

/// Snapshot of an existing project file awaiting overwrite confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingProjectReplace {
    pub(crate) path: PathBuf,
    pub(crate) identity: FileIdentity,
}

impl Document {
    /// Ordinary Save, the suggested path and an edited path all pass through
    /// the same authority decision. A new file is claimed only on publication.
    pub(in crate::controller::dispatch) fn save_plan(
        &self,
        io: &dyn HostIo,
        request: SaveRequest,
    ) -> Result<SavePlan> {
        let current_mode = || {
            self.disk_identity
                .map_or(WriteMode::CreateNew, WriteMode::ReplaceMatching)
        };
        let (path, mode, after) = match request {
            SaveRequest::Current(after) => match self.current_save_path() {
                None => return Ok(SavePlan::Choose(after)),
                Some(path) => (path.to_owned(), current_mode(), AfterSave::Direct(after)),
            },
            SaveRequest::Hub(path) => {
                ensure!(
                    path.file_name().is_some() && !io.is_dir(&path),
                    "Choose a project filename"
                );
                let mode = if self
                    .current_save_path()
                    .is_some_and(|cur| io.paths_equivalent(cur, &path))
                {
                    current_mode()
                } else if io.exists(&path) {
                    let target = io.resolve_output_path(&path, None)?;
                    let identity = io.file_identity(&target)?;
                    return Ok(SavePlan::Confirm(PendingProjectReplace { path, identity }));
                } else {
                    WriteMode::CreateNew
                };
                (path, mode, AfterSave::Hub)
            }
            SaveRequest::Approved(approval) => (
                approval.plan().path.clone(),
                WriteMode::ReplaceMatching(approval.plan().identity),
                AfterSave::Hub,
            ),
            SaveRequest::Chosen(file) => (file.into_path(), WriteMode::Replace, AfterSave::Hub),
            SaveRequest::Copy(path) => {
                return Ok(SavePlan::Copy(ProjectWrite {
                    path,
                    mode: WriteMode::Replace,
                }))
            }
            SaveRequest::Explicit(path) => (path, WriteMode::Replace, AfterSave::Direct(None)),
        };
        Ok(SavePlan::Write(ProjectWrite { path, mode }, after))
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
        self.disk_identity = written.identity;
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
    pub(in crate::controller::dispatch) fn new(
        document: &'a Document,
        assets: &'a AssetCatalogs,
        io: &'a dyn HostIo,
    ) -> Self {
        Self {
            document,
            assets,
            io,
        }
    }

    pub fn resolve_output_path(&self, requested: &Path) -> Result<PathBuf> {
        self.io
            .resolve_output_path(requested, self.document.current_save_path())
    }

    pub(in crate::controller) fn render_target(
        &self,
        requested: &Path,
        stereo: bool,
        authority: WriteMode,
    ) -> Result<(PathBuf, WriteMode)> {
        let path = self.resolve_output_path(requested)?;
        let mode = if stereo && self.io.exists(&path) {
            ensure!(
                authority == WriteMode::Replace && self.io.is_file(&path),
                "Choose an unused WAV name or use the file dialog to replace {}",
                path.display()
            );
            WriteMode::ReplaceMatching(self.io.file_identity(&path)?)
        } else {
            WriteMode::CreateNew
        };
        Ok((path, mode))
    }

    pub(in crate::controller) fn groove_generation(&self) -> Generation {
        self.assets.groove_generation()
    }

    pub(crate) fn document(&self) -> &Document {
        self.document
    }

    pub(in crate::controller::dispatch) fn remap_recovery(
        &self,
        project: Project,
        path: &Path,
    ) -> Result<Project> {
        let parent = absolute_parent_with_io(self.io, path)?;
        Ok(project.remap_sample_locators(|_, locator| {
            if !explicit_relative(locator) {
                return None;
            }
            let path = crate::host_io::canonical_or_pending(self.io, &parent.join(locator));
            relative_path(self.document.asset_base(), &path)
        }))
    }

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

    pub(in crate::controller::dispatch) fn samples(&self) -> &'a ResolvedSamples {
        self.document
            .preview
            .as_ref()
            .map_or(self.assets.resolved(), |trial| &trial.original_samples)
    }

    pub(crate) fn portable_bundle(&self) -> Result<PortableBundle> {
        PortableBundle::prepare(
            self.project(),
            self.flags(),
            self.assets.filter_grooves(),
            |key, locator| {
                self.resolved_sample(key, locator)
                    .filter(|path| self.io.is_file(path))
            },
        )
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

    pub fn required_sample_issues(&self) -> Vec<&'a cadence_core::assets::SampleIssue> {
        self.samples().required_issues(self.score())
    }

    pub fn ready(&self) -> bool {
        self.required_sample_issues().is_empty()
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

    fn groove_bank_ref_for_save(
        &self,
        project: &Project,
        parent: &Path,
    ) -> Option<cadence_core::filter_patterns::GrooveBankRef> {
        if project.used_filter_groove_slots().is_empty() {
            return None;
        }
        let active = self.assets.filter_grooves();
        if active.is_empty() {
            return project.groove_bank.clone();
        }
        let Some(source) = active.source_path() else {
            return project.groove_bank.clone();
        };
        let parent_canon = crate::host_io::canonical_or_pending(self.io, parent);
        let source_canon = crate::host_io::canonical_or_pending(self.io, source);
        let locator = if let Ok(rel) = source_canon.strip_prefix(&parent_canon) {
            portable_relative_locator(rel)
        } else if let Some(rel) = self
            .assets
            .filter_groove_search_roots()
            .iter()
            .find_map(|r| {
                let root_canon = crate::host_io::canonical_or_pending(self.io, r);
                source_canon
                    .strip_prefix(&root_canon)
                    .ok()
                    .and_then(portable_relative_locator)
            })
        {
            Some(rel)
        } else {
            relative_path(&parent_canon, &source_canon)
        }?;
        Some(cadence_core::filter_patterns::GrooveBankRef {
            path: locator,
            fingerprint: active.fingerprint(),
        })
    }

    fn write(
        &self,
        write: ProjectWrite,
        recording: &crate::RecordingState,
    ) -> Result<WrittenDocument> {
        let ProjectWrite { path, mode } = write;
        let target = self.io.resolve_output_path(&path, None)?;
        let parent = target
            .parent()
            .context("Missing project directory")?
            .to_owned();
        if parent != *self.document.asset_base() {
            recording.require_released()?;
        }
        let mode = match mode {
            WriteMode::Replace if !self.io.exists(&target) => WriteMode::CreateNew,
            other => other,
        };
        let mut project = self
            .project()
            .clone()
            .remap_sample_locators(|key, locator| {
                self.relativize_sample_locator(key, locator, &parent)
            });
        project.groove_bank = self.groove_bank_ref_for_save(&project, &parent);
        project.validate()?;
        let rebased_score = sample_bindings_changed(self.project(), &project)
            .then(|| self.document.compile_candidate(&project))
            .transpose()?;
        self.io
            .save_document(&target, &project, self.flags(), mode)?;
        let identity = self.io.file_identity(&target).ok();
        Ok(WrittenDocument {
            project,
            rebased_score,
            parent,
            path,
            identity,
        })
    }
}

fn portable_relative_locator(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            std::path::Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn explicit_relative(path: &str) -> bool {
    path.starts_with("./") || path.starts_with("../")
}

struct WrittenDocument {
    project: Project,
    rebased_score: Option<cadence_core::score::ScoreWindow>,
    parent: PathBuf,
    path: PathBuf,
    identity: Option<FileIdentity>,
}

pub(in crate::controller::dispatch) enum SaveRequest {
    Current(Option<AfterProjectSave>),
    Hub(PathBuf),
    Approved(crate::confirmation::ApprovedReplacement<PendingProjectReplace>),
    Chosen(crate::file_hub::ChosenFile<crate::file_hub::ProjectFile>),
    Explicit(PathBuf),
    Copy(PathBuf),
}

pub(in crate::controller::dispatch) enum AfterSave {
    Direct(Option<AfterProjectSave>),
    Hub,
}

pub(in crate::controller::dispatch) enum SavePlan {
    Choose(Option<AfterProjectSave>),
    Confirm(PendingProjectReplace),
    Write(ProjectWrite, AfterSave),
    Copy(ProjectWrite),
}

/// Only the destination resolver can grant permission to replace an existing file.
pub(in crate::controller::dispatch) struct ProjectWrite {
    path: PathBuf,
    mode: WriteMode,
}

pub(in crate::controller::dispatch::playback) struct SaveChanges {
    pub(in crate::controller::dispatch::playback) base: bool,
    pub(in crate::controller::dispatch::playback) samples: bool,
}

impl ProjectWrite {
    pub(in crate::controller::dispatch) fn copy_to(
        self,
        source: &DurableDocument<'_>,
        recording: &crate::RecordingState,
    ) -> Result<()> {
        source.write(self, recording).map(drop)
    }

    pub(in crate::controller::dispatch::playback) fn publish(
        self,
        document: &mut Document,
        assets: &AssetCatalogs,
        recording: &crate::RecordingState,
        io: &dyn HostIo,
    ) -> Result<SaveChanges> {
        let written = DurableDocument::new(document, assets, io).write(self, recording)?;
        Ok(document.acknowledge_save(written))
    }
}

impl DurableDocument<'_> {
    pub(in crate::controller::dispatch) fn write_processed_wav(
        &self,
        source: &str,
        suffix: &str,
        bytes: &[u8],
    ) -> Result<GeneratedSample> {
        let (locator, path) =
            self.unique_sample_paths("samples", &format!("{source}-{suffix}"), suffix)?;
        self.io
            .write_atomic(
                &path,
                cadence_core::sampler::MAX_SAMPLE_FILE_BYTES,
                bytes,
                WriteMode::CreateNew,
            )
            .with_context(|| format!("Writing processed WAV '{}'", path.display()))?;
        self.prepare_generated_wav(&path, &locator)
            .with_context(|| format!("Could not load processed WAV saved at {}", path.display()))
    }

    /// Execute `SessionOp::WriteSampleRiffMetadata`: losslessly rewrite RIFF `inst`/`smpl`/`cue `/`LIST/adtl/labl`
    /// chunks inside the source WAV file via `HostIo` without touching audio PCM/compressed frames.
    pub(in crate::controller::dispatch) fn write_sample_metadata(
        &self,
        key: ModuleSampleKey,
    ) -> Result<String> {
        use cadence_core::sampler::{
            decode_sample_bytes, update_wav_riff_metadata_bytes, SampleMetadata,
            MAX_SAMPLE_FILE_BYTES,
        };
        let smp = crate::param_ops::sampler_module(self.project(), key)
            .context("Sampler module missing")?;
        let locator = smp
            .path
            .as_deref()
            .context("Sampler has no audio file assigned")?;
        let sample = self.samples().sample(key).context("Sample is not loaded")?;
        let resolved = sample.resolved_path.clone();
        ensure!(
            crate::sample_deck::is_wav_locator(Some(locator))
                || resolved
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("wav")),
            "RIFF cue/loop metadata can only be written to WAV files (not '{}')",
            resolved
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(locator)
        );
        let requested_path = if explicit_relative(locator) {
            self.asset_base().join(locator)
        } else if Path::new(locator).is_absolute() {
            PathBuf::from(locator)
        } else {
            resolved.clone()
        };
        let target = self
            .io
            .resolve_output_path(&requested_path, self.document.current_save_path())?;
        ensure!(
            self.io.paths_equivalent(&target, &resolved),
            "Choose a sample file without redirection: {}",
            requested_path.display()
        );
        let identity = self
            .io
            .file_identity(&target)
            .with_context(|| format!("Inspecting WAV '{}'", target.display()))?;
        let existing = self
            .io
            .read_bounded(&target, MAX_SAMPLE_FILE_BYTES)
            .with_context(|| format!("Failed reading WAV '{}'", target.display()))?;
        let decoded = decode_sample_bytes(
            &existing,
            sample.name.clone(),
            sample.path_label.clone(),
            target.clone(),
        )
        .with_context(|| format!("Inspecting WAV audio frames in '{}'", target.display()))?;
        ensure!(
            decoded.sample_rate == sample.sample_rate
                && decoded.frames == sample.frames
                && decoded.left == sample.left
                && decoded.right == sample.right,
            "Sample '{}' changed on disk since loading; reload samples before writing RIFF metadata",
            target.display()
        );
        let meta: SampleMetadata = smp.to_riff_metadata(decoded.frames, Some(&decoded.meta));
        let updated =
            update_wav_riff_metadata_bytes(&existing, decoded.sample_rate, decoded.frames, &meta)?;
        self.io
            .write_atomic(
                &target,
                MAX_SAMPLE_FILE_BYTES,
                &updated,
                WriteMode::ReplaceMatching(identity),
            )
            .with_context(|| format!("Failed writing WAV metadata to '{}'", target.display()))?;

        let fname = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(locator);
        Ok(format!(
            "Wrote RIFF metadata to '{fname}' ({} slice{} · loop {})",
            meta.slices.len(),
            if meta.slices.len() == 1 { "" } else { "s" },
            meta.loop_mode.label()
        ))
    }

    pub(in crate::controller) fn retry_recording_path(
        &self,
        output: &Path,
        name: &str,
    ) -> Result<Option<(String, PathBuf)>> {
        self.io
            .exists(output)
            .then(|| self.recording_paths(name))
            .transpose()
    }

    pub(crate) fn unique_sample_paths(
        &self,
        subdir: &str,
        rack_name: &str,
        fallback_slug: &str,
    ) -> Result<(String, PathBuf)> {
        let slug = crate::slugify(rack_name, fallback_slug, Some(48));
        let base = self.asset_base();
        let project = self.project();
        const MAX_OUTPUT_CANDIDATES: usize = 10_000;
        for suffix in 0..MAX_OUTPUT_CANDIDATES {
            let rel = if suffix == 0 {
                format!("{subdir}/{slug}.wav")
            } else {
                format!("{subdir}/{slug}-{}.wav", suffix + 1)
            };
            let abs = base.join(&rel);
            if !self.io.exists(&abs) && !project.references_sample(&rel) {
                self.check_generated_output(&abs)?;
                return Ok((rel, abs));
            }
        }
        bail!("No unused WAV filename for {slug} in {subdir}")
    }

    pub(crate) fn check_generated_output(&self, path: &Path) -> Result<()> {
        self.io
            .check_generated_output(path, self.document().current_save_path())
    }

    pub(crate) fn prepare_generated_wav(
        &self,
        path: &Path,
        locator: &str,
    ) -> Result<GeneratedSample> {
        self.check_generated_output(path)?;
        let sample = self
            .io
            .load_sample_file(path, Some(locator.to_owned()))
            .with_context(|| format!("Loading generated WAV {}", path.display()))?;
        ensure!(
            sample.resolved_path == path && sample.path_label == locator,
            "Decoded sample does not match {}",
            path.display()
        );
        GeneratedSample::new(self.asset_base(), sample)
    }
}
