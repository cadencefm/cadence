//! The filesystem: the one place below the program itself where a file is opened.
//!
//! A read stops at the cap of what it reads, and a write replaces a file wholly or not
//! at all. Whatever is kept is read and written through `cadence-formats` and
//! `cadence-audio-codec`; this crate knows where things are and those know what they
//! are.
//!
//! Each storage interface is defined beside the value it stores and implemented here,
//! so a session is handed a store without learning that it is a disk.

mod file;

use cadence_formats::project;
use cadence_model::project::Project;
use cadence_model::store::{ProjectStore, StoreError};
use std::path::Path;

/// The most bytes read as a project's file.
const PROJECT_BYTES: u64 = 16 * 1024 * 1024;

/// Projects kept as files.
#[derive(Clone, Copy, Debug, Default)]
pub struct Disk;

impl ProjectStore for Disk {
    fn load(&self, path: &Path) -> Result<Project, StoreError> {
        let bytes = file::read(path, PROJECT_BYTES)?;
        project::decode(&bytes).map_err(StoreError::Malformed)
    }

    fn save(&self, path: &Path, project: &Project) -> Result<(), StoreError> {
        file::replace(path, &project::encode(project))
    }
}

#[cfg(test)]
mod tests;
