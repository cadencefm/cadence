//! The filesystem: the one place below the program itself where a file is opened.
//!
//! Reads are bounded, writes replace a file wholly or not at all, and a song being
//! edited is locked against a second editor. Whatever is kept is read and written
//! through `cadence-formats` and `cadence-audio-codec`; this crate knows where things
//! are and those know what they are.
//!
//! Each storage interface is defined beside the value it stores and implemented here,
//! so a session is handed a store without learning that it is a disk.

use cadence_model::project::Project;
use cadence_model::store::{ProjectStore, StoreError};
use std::path::Path;

/// Projects kept as files.
#[derive(Clone, Copy, Debug, Default)]
pub struct Disk;

impl ProjectStore for Disk {
    fn load(&self, path: &Path) -> Result<Project, StoreError> {
        let _ = path;
        todo!("a bounded read of a project file, decoded by the formats")
    }

    fn save(&self, path: &Path, project: &Project) -> Result<(), StoreError> {
        let _ = (path, project);
        todo!("a project encoded by the formats and written in the file's place")
    }
}
