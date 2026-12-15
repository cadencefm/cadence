//! The program as a library: the one driver, and the command line and the shells
//! around it as they are built.
//!
//! `main` only composes. Everything it composes is here, so a test drives the editor
//! the binary runs.

pub mod driver;
#[cfg(feature = "gui")]
pub mod shell;
