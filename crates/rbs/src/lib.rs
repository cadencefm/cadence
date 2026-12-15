//! ReBirth songs read as Cadence projects.

use cadence_model::project::{Project, Refused};

/// Why bytes are not a song that can be brought in.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Not a ReBirth song file.
    NotASong,
    /// A song whose contents make a project the model does not accept.
    Refused(Refused),
}

/// The project a ReBirth song file describes.
pub fn import(bytes: &[u8]) -> Result<Project, Fault> {
    let _ = bytes;
    todo!("a ReBirth song's devices and patterns as racks, material and lanes")
}
