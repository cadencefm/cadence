//! The program as a library: the one driver, and the command line, the shells and the
//! connection to control clients around it as they are built.
//!
//! `main` only composes. Everything it composes is here, so a test drives the editor
//! the binary runs.

pub mod cli;
pub mod control;
pub mod driver;
pub mod render;
#[cfg(feature = "gui")]
pub mod shell;
