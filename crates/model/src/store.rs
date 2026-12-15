//! Where projects are kept, and why what was found there was not one.
//!
//! The interface sits beside the value it stores. Whoever keeps projects on a disk
//! implements it, a test implements it in memory, and a session is handed one without
//! learning which.

mod fault;

pub use fault::{Fault, Kind, Why};

use crate::project::Project;
use std::io;
use std::path::Path;

/// Why a project was not loaded or not saved.
#[derive(Clone, Debug, PartialEq)]
pub enum StoreError {
    /// Nothing is kept there.
    Missing,
    /// The place could not be read or written.
    Io(io::ErrorKind),
    /// More is kept there than a file of its kind holds, so none of it was read.
    TooLarge,
    /// What is kept there is not a project: where in it, and why.
    Malformed(Fault),
}

/// Somewhere projects are kept, each at a path.
pub trait ProjectStore {
    fn load(&self, path: &Path) -> Result<Project, StoreError>;

    /// Keeps `project` at `path` in the place of anything already there, wholly or not
    /// at all.
    fn save(&self, path: &Path, project: &Project) -> Result<(), StoreError>;
}
