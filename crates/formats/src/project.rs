//! A project as bytes.

use cadence_model::project::{Project, Refused};

/// Why bytes are not a project.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Not the format's syntax.
    Syntax,
    /// Written by a version of the format this one does not read.
    Version(u32),
    /// Well formed, and not a project the model accepts.
    Refused(Refused),
}

/// The project some bytes hold.
pub fn decode(bytes: &[u8]) -> Result<Project, Fault> {
    let _ = bytes;
    todo!("the project format, read into a checked project")
}

/// A project as the bytes that hold it.
pub fn encode(project: &Project) -> Vec<u8> {
    let _ = project;
    todo!("the project format, written")
}
