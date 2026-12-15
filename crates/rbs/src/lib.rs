//! ReBirth RB-338 songs read as Cadence projects.
//!
//! Supports both ReBirth song containers:
//! - ReBirth 2.0 IFF (`CAT ... RB40`, file versions 4.0, 4.1, and 4.2)
//! - ReBirth 1.x Standard MIDI File (`MThd` with a 7-bit-packed `TinY` SysEx block)

#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
    )
)]

mod automation;
mod calibration;
mod convert;
mod parse_iff;
mod parse_smf;
mod patterns;
mod sections;
mod song;

#[cfg(test)]
mod tests;

use cadence_model::project::{Project, Refused};

/// Maximum ReBirth song payload size accepted by [`import`] (16 MiB).
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Which ReBirth binary container a byte stream uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// ReBirth 2.0 IFF (`CAT ... RB40`).
    Iff,
    /// ReBirth 1.x Standard MIDI File (`MThd` with `TinY` SysEx).
    Smf,
}

/// Which structural chunk or section of a ReBirth container faulted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chunk {
    Head,
    Glob,
    Devl,
    Trkl,
    Mixr,
    Dely,
    Pcf,
    Dist,
    Comp,
    Tb303,
    Tr808,
    Tr909,
    Trak,
    MThd,
    MTrk,
    SysEx,
}

/// ReBirth song format version triple carried in `HEAD` or a 1.x `TinY` SysEx header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
    pub revision: u8,
}

/// Why bytes are not a ReBirth song that can be brought in.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Bytes do not identify a ReBirth song file.
    NotASong,
    /// Payload exceeds [`MAX_BYTES`].
    TooLarge { bytes: usize, max: usize },
    /// Container, chunk, track, or variable-length field ended early.
    Truncated {
        container: Container,
        chunk: Option<Chunk>,
    },
    /// Container framing, header magic, chunk size, or variable-length integer is invalid.
    Malformed {
        container: Container,
        chunk: Option<Chunk>,
    },
    /// A required container chunk is absent.
    Missing { container: Container, chunk: Chunk },
    /// Container version is outside the supported range.
    UnsupportedVersion {
        container: Container,
        version: Version,
    },
    /// A song whose contents make a project the model does not accept.
    Refused(Refused),
}

impl From<Refused> for Fault {
    fn from(refused: Refused) -> Self {
        Self::Refused(refused)
    }
}

/// Parse either ReBirth binary container into one typed song representation.
pub(crate) fn parse_song(bytes: &[u8]) -> Result<song::RbsSong, Fault> {
    if bytes.len() > MAX_BYTES {
        return Err(Fault::TooLarge {
            bytes: bytes.len(),
            max: MAX_BYTES,
        });
    }
    if bytes.starts_with(b"CAT ") {
        parse_iff::parse(bytes)
    } else if bytes.starts_with(b"MThd") {
        parse_smf::parse(bytes)
    } else {
        Err(Fault::NotASong)
    }
}

/// The project a ReBirth song file describes.
pub fn import(bytes: &[u8]) -> Result<Project, Fault> {
    let song = parse_song(bytes)?;
    convert::into_project(&song)
}
