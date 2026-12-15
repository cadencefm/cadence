//! What every file here has in common: it is JSON, it says first which format it is
//! written in, and it is laid out to be read and compared.

use crate::place::At;
use crate::{layout, shape};
use cadence_model::store::{Fault, Why};
use serde::{Deserialize, Serialize};

/// What every format's file says first.
#[derive(Deserialize)]
struct Versioned {
    format: u32,
}

/// The file the bytes hold, which is written in `format`. A file in another format is
/// not read as far as its shape.
pub(crate) fn read<'de, F: Deserialize<'de>>(bytes: &'de [u8], format: u32) -> Result<F, Fault> {
    let versioned: Versioned = shape::read(bytes)?;
    if versioned.format != format {
        let said = At::ROOT.key("format");
        return Err(said.fault(Why::Version(versioned.format)));
    }
    shape::read(bytes)
}

/// A file as its bytes.
pub(crate) fn write<F: Serialize>(file: &F) -> Vec<u8> {
    let compact = serde_json::to_vec(file)
        .expect("a file is made of text, numbers and lists, which JSON holds");
    layout::lay_out(&compact)
}

/// Whether a switch is off, which a file says by leaving it out.
pub(crate) fn is_false(flag: &bool) -> bool {
    !flag
}
