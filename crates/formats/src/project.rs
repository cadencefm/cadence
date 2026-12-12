//! Flat JSON document persistence for Cadence projects (`Project` + `LiveFlags`)
//! and session crash-recovery snapshots.

use crate::dto::project::{DocumentFileDto, ProjectDto};
use anyhow::{ensure, Context, Result};
use cadence_core::material::Project;
use cadence_core::mixer::LiveFlags;
use cadence_core::store::{
    read_bounded, write_atomic, SessionDir, MAX_PROJECT_BYTES, MAX_RECOVERY_BYTES,
};
use serde::{de::DeserializeOwned, Deserialize};
use std::path::Path;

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
    let bytes = read_bounded(path, MAX_PROJECT_BYTES)?;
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
pub fn save_document(path: &Path, project: &Project, flags: &LiveFlags) -> Result<()> {
    project.validate()?;
    write_atomic(path, MAX_PROJECT_BYTES, |buf| {
        write_document_json(&mut *buf, project, flags)
    })
}

/// Atomically write a crash-recovery snapshot inside `session` without touching the user's saved project.
pub fn write_session_recovery(
    session: &SessionDir,
    project: &Project,
    flags: &LiveFlags,
) -> Result<()> {
    project.validate()?;
    write_atomic(&session.recovery_path(), MAX_RECOVERY_BYTES, |buf| {
        write_document_json(&mut *buf, project, flags)
    })
}

/// Load and validate a crash-recovery snapshot from `session` if one exists.
pub fn load_session_recovery(session: &SessionDir) -> Result<Option<(Project, LiveFlags)>> {
    let path = session.recovery_path();
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = read_bounded(&path, MAX_RECOVERY_BYTES)?;
    let (project, flags) = parse_document_json(&bytes).context("Invalid recovery snapshot")?;
    Ok(Some((project, flags)))
}
