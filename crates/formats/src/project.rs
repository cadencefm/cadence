//! Flat JSON document persistence for Cadence projects (`Project` + `LiveFlags`)
//! and session crash-recovery snapshots.

use crate::dto::project::{DocumentFileDto, ProjectDto};
use anyhow::{ensure, Context, Result};
use cadence_core::material::Project;
use cadence_core::mixer::LiveFlags;
use cadence_core::store::{
    read_bounded, write_atomic, Destination, InstanceLock, MAX_PROJECT_BYTES, MAX_RECOVERY_BYTES,
};
use serde::{de::DeserializeOwned, Deserialize};
use std::path::{Path, PathBuf};

/// Read only the identity first. Unknown fields are skipped here so the field
/// order of an incompatible file cannot mask its version. The full DTO is strict.
#[derive(Deserialize)]
pub(crate) struct ProjectIdentity {
    version: u32,
}

impl ProjectIdentity {
    pub(crate) fn check(self) -> Result<()> {
        Project::validate_version(self.version)
    }
}

fn decode_project<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    ensure!(
        bytes.len() as u64 <= MAX_PROJECT_BYTES,
        "Project exceeds {MAX_PROJECT_BYTES} byte limit"
    );
    serde_json::from_slice::<ProjectIdentity>(bytes)
        .context("Invalid project identity")?
        .check()?;
    serde_json::from_slice(bytes).context("Invalid project document")
}

/// Serialize an authored [`Project`] and its live mute/solo [`LiveFlags`] into one
/// flat JSON document in canonical field order, omitting `flags` when empty.
pub fn write_document_json(buf: &mut Vec<u8>, project: &Project, flags: &LiveFlags) -> Result<()> {
    let mut pruned = flags.clone();
    project.prune_flags(&mut pruned);
    let dto = DocumentFileDto::from_parts(project, &pruned);
    serde_json::to_writer_pretty(&mut *buf, &dto)?;
    buf.push(b'\n');
    Ok(())
}

/// Deserialize a flat JSON document into `(Project, LiveFlags)`, enforcing strict
/// `deny_unknown_fields` and domain validation across both project and flag payloads.
pub fn parse_document_json(bytes: &[u8]) -> Result<(Project, LiveFlags)> {
    let parsed: DocumentFileDto = decode_project(bytes)?;
    let (project, flags) = parsed.into_parts()?;
    project.validate()?;
    project.validate_flags(&flags)?;
    Ok((project, flags))
}

/// Serialize a standalone [`Project`] (without live flags) as pretty JSON.
pub fn write_project_json(buf: &mut Vec<u8>, project: &Project) -> Result<()> {
    let dto = ProjectDto::from(project);
    serde_json::to_writer_pretty(&mut *buf, &dto)?;
    buf.push(b'\n');
    Ok(())
}

/// Deserialize and validate a standalone [`Project`] from JSON bytes.
pub fn parse_project_json(bytes: &[u8]) -> Result<Project> {
    let parsed: ProjectDto = decode_project(bytes)?;
    let project = Project::try_from(parsed)?;
    project.validate()?;
    Ok(project)
}

/// Load and validate a flat Cadence project document `(Project, LiveFlags)` from disk.
pub fn load_document(path: &Path) -> Result<(Project, LiveFlags)> {
    load_playable(path, MAX_PROJECT_BYTES)
}

/// A document that parses can still fail to compile, and only one that plays can be opened.
fn load_playable(path: &Path, max_bytes: u64) -> Result<(Project, LiveFlags)> {
    let bytes = read_bounded(path, max_bytes)?;
    let (project, flags) = parse_document_json(&bytes)?;
    project.compile_with_grooves(
        &flags,
        &[],
        cadence_core::filter_patterns::FilterGrooveCatalog::default().compiled_bank(),
    )?;
    Ok((project, flags))
}

/// Load and validate a Cadence [`Project`] from disk, discarding saved `LiveFlags`.
pub fn load_project(path: &Path) -> Result<Project> {
    load_document(path).map(|(project, _)| project)
}

/// Atomically persist `(Project, LiveFlags)` to `path` with bounded size enforcement.
pub fn save_document(to: &Destination, project: &Project, flags: &LiveFlags) -> Result<()> {
    project.validate()?;
    let mut bytes = Vec::new();
    write_document_json(&mut bytes, project, flags)?;
    to.write(MAX_PROJECT_BYTES, &bytes)
}

/// The newest unsaved work an interrupted session left that can still be read.
#[derive(Debug)]
pub struct InterruptedWork {
    pub project: Project,
    pub flags: LiveFlags,
    /// Newer snapshots that were skipped, newest first.
    pub unreadable: Vec<UnreadableSnapshot>,
    /// How many older snapshots wait behind this one.
    pub earlier: usize,
}

/// A recovery snapshot this build cannot open, for example one from another project version.
#[derive(Debug)]
pub struct UnreadableSnapshot {
    pub path: PathBuf,
    error: anyhow::Error,
}

impl UnreadableSnapshot {
    /// Where the snapshot is and why it cannot be read.
    pub fn into_error(self) -> anyhow::Error {
        self.error.context(format!(
            "Cannot read recovery snapshot {}",
            self.path.display()
        ))
    }
}

/// The crash-recovery snapshots of the running session and the interrupted ones before it.
///
/// It holds the session lock, so a session directory has only one at a time. The snapshots
/// already there when it opens are what interrupted sessions left, and
/// [`Self::restore`] chooses from those alone. A snapshot the running session starts is
/// never offered back to it.
#[derive(Debug)]
pub struct SessionRecovery {
    lock: InstanceLock,
    /// Oldest first.
    interrupted: Vec<PathBuf>,
}

impl SessionRecovery {
    pub fn open(lock: InstanceLock) -> Result<Self> {
        let interrupted = lock.session().recovery_paths()?;
        Ok(Self { lock, interrupted })
    }

    /// Save unsaved work beside any snapshots already in the session.
    pub fn start(&mut self, project: &Project, flags: &LiveFlags) -> Result<RecoverySnapshot> {
        let snapshot = RecoverySnapshot {
            path: self.lock.session().next_recovery_path()?,
        };
        // A snapshot deleted by hand frees its name for this one.
        self.interrupted.retain(|path| *path != snapshot.path);
        snapshot.update(project, flags)?;
        Ok(snapshot)
    }

    /// The work [`Self::restore`] would bring back, leaving its snapshot where it is.
    pub fn newest(&self) -> Result<Option<InterruptedWork>> {
        Ok(self.newest_readable()?.map(|(_, work)| work))
    }

    /// Read the newest interrupted work that can be read and take over its snapshot. Any
    /// other snapshot stays where it is.
    pub fn restore(&mut self) -> Result<Option<(RecoverySnapshot, InterruptedWork)>> {
        let Some((index, work)) = self.newest_readable()? else {
            return Ok(None);
        };
        let path = self.interrupted.remove(index);
        Ok(Some((RecoverySnapshot { path }, work)))
    }

    /// Fails with the newest snapshot's error when snapshots exist but none can be read.
    fn newest_readable(&self) -> Result<Option<(usize, InterruptedWork)>> {
        let mut unreadable = Vec::new();
        for (index, path) in self.interrupted.iter().enumerate().rev() {
            match load_playable(path, MAX_RECOVERY_BYTES) {
                Ok((project, flags)) => {
                    let work = InterruptedWork {
                        project,
                        flags,
                        unreadable,
                        earlier: index,
                    };
                    return Ok(Some((index, work)));
                }
                Err(error) => unreadable.push(UnreadableSnapshot {
                    path: path.clone(),
                    error,
                }),
            }
        }
        unreadable.into_iter().next().map_or(Ok(None), |newest| {
            let error = newest.into_error();
            Err(match self.interrupted.len() {
                1 => error,
                count => error.context(format!("None of {count} recovery snapshots can be read")),
            })
        })
    }
}

/// A snapshot on disk that belongs to the running session, which either started it or
/// restored it.
///
/// Rewriting and removing a snapshot both need this handle, and [`SessionRecovery`] gives
/// out one for each. Autosaving, saving or discarding other work cannot reach it.
#[derive(Debug)]
pub struct RecoverySnapshot {
    path: PathBuf,
}

impl RecoverySnapshot {
    /// Atomically replace this snapshot without touching the saved song.
    pub fn update(&self, project: &Project, flags: &LiveFlags) -> Result<()> {
        project.validate()?;
        write_atomic(&self.path, MAX_RECOVERY_BYTES, |buf| {
            write_document_json(&mut *buf, project, flags)
        })
    }

    /// Delete this snapshot once its work is saved or discarded.
    pub fn remove(self) {
        let _ = std::fs::remove_file(self.path);
    }
}
