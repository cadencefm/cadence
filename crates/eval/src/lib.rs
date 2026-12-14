//! Reading a project: what every node yields at any time, and what every parameter is
//! at any moment of the song.

pub mod clock;
mod curve;
pub mod draw;
pub mod driven;
#[cfg(test)]
mod fixture;
pub mod notes;
pub mod stream;
pub mod walk;
