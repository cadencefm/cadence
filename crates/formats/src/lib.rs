//! File formats: how a project, a preset, a groove bank, a take and the user's
//! settings are written as bytes, and nothing about where the bytes are kept.
//!
//! Each format is a pair of functions over bytes. Reading ends in a checked value of
//! the model or in a [`Fault`](cadence_model::store::Fault), which says where in the
//! file and why: there is no decoded project that was not checked.
//! Nothing here opens a file, starts a thread or reads the environment.
//!
//! A format is the one the editor writes now. No reader for an earlier one is kept.
//!
//! The project's file and the groove bank's are built. A preset, a take and the
//! settings each get a module here when the value they hold is settled.
//!
//! # How a format is written
//!
//! A file is JSON, and each kind of file has a module here that says what is in it as
//! plain structures private to this crate. Five rules hold for all of them.
//!
//! - **What is wrong is a fact, found by its place.** A fault says where, as the
//!   path of keys and entries of lists from the file's root, and why, as a value
//!   with no words: a key written twice, a key the format has no place for, one it
//!   needs that is not written, a value of another kind than its place holds. What
//!   the JSON reader refuses as it reads the text is found instead by the line and
//!   column where it stopped, and whether the text ended before a value was whole or
//!   holds what JSON does not, a number or text no value holds (`1e400`, `"\ud800"`)
//!   among it.
//! - **A value that is right or wrong on its own is checked as it is read from its
//!   place.** A structure holds an identity, a name and a choice as they are written,
//!   and each is read into the model's own value at its path.
//! - **A value is written whole and read whole.** A model value with public fields is
//!   taken apart in full where it is written and made in full where it is read, so a
//!   field added to it does not compile until a file holds it.
//! - **A value that is right only where it lies is given to its owner.** Whether a
//!   module has a parameter, whether cables make a graph, whether a lane's rack is
//!   there: the owner's own constructor says, and its refusal is the fault, found by
//!   its path in the file.
//! - **A parameter is written under its table's name, in the form its specification
//!   keeps it in.** A file never holds a choice as its place in a list or a number as
//!   text made for a person. A parameter a file leaves out rests where its kind
//!   starts it; a name its table does not have is a fault. A new parameter is a row in
//!   its table and no change here.
//!
//! A file is laid out to be read and compared: a value is on one line when it fits
//! there, and otherwise each of its parts has a line. What is written is always what
//! writing it again would give.

pub mod groove_bank;
mod json;
mod layout;
mod params;
mod place;
pub mod project;
mod shape;
#[cfg(test)]
mod sweep;
mod text;
