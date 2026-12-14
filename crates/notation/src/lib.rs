//! How values are written and read: units, named choices and note names.
//!
//! Nothing here knows what a rack or a project is. The signal crate's modes
//! are given their names here, because a name is not signal math.

pub mod choice;
mod modes;
pub mod note;
pub mod units;
