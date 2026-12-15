//! What every file here has in common: it is JSON, it says first which format it is
//! written in, and it is laid out to be read and compared.

use crate::layout;
use crate::place::At;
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
    let versioned: Versioned = serde_json::from_slice(bytes).map_err(|error| shape(&error))?;
    if versioned.format != format {
        let said = At::ROOT.key("format");
        return Err(said.fault(Why::Version(versioned.format)));
    }
    serde_json::from_slice(bytes).map_err(|error| shape(&error))
}

/// A file as its bytes.
pub(crate) fn write<F: Serialize>(file: &F) -> Vec<u8> {
    let compact = serde_json::to_vec(file)
        .expect("a file is made of text, numbers and lists, which JSON holds");
    layout::lay_out(&compact)
}

/// What is wrong with a file that is not JSON, or not JSON in its format's shape.
fn shape(error: &serde_json::Error) -> Fault {
    At::ROOT.fault(Why::Shape {
        line: error.line(),
        column: error.column(),
        detail: error.to_string(),
    })
}

/// Whether a switch is off, which a file says by leaving it out.
pub(crate) fn is_false(flag: &bool) -> bool {
    !flag
}
