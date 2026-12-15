//! One open song and everything that happens to it without a screen.
//!
//! A [`Session`] owns the song, its history, what is being played and the link to
//! whatever plays it. Tiles, lenses, overlays, keys and wording live above it and it
//! cannot name them.
//!
//! Nobody is handed the whole session but the program that composes it. Every other
//! caller receives it as the capabilities it named ([`capability`]), so what a caller
//! cannot do is absent from its signature.
//!
//! # Adding a capability
//!
//! Write the trait in [`capability`], with the types its methods exchange beside it,
//! and implement it for [`Session`] by delegating to the part of the session that owns
//! the state. A capability never returns that state for the caller to change.

pub mod capability;
mod session;
pub mod song;

pub use session::Session;
