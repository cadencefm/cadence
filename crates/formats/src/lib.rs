//! File formats: how a project, a preset, a groove bank, a take and the user's
//! settings are written as bytes, and nothing about where the bytes are kept.
//!
//! Each format is a pair of functions over bytes. Reading ends in a checked value of
//! the model or in a fault: there is no decoded project that was not checked. Nothing
//! here opens a file, starts a thread or reads the environment.
//!
//! A format is the one the editor writes now. No reader for an earlier one is kept.

pub mod project;
