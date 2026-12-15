//! Reading a project: what every node yields at any time, and what every parameter is
//! at any moment of the song.

mod clock;
mod conductor;
mod curve;
mod draw;
pub mod driven;
#[cfg(test)]
mod fixture;
pub mod freeze;
mod memory;
pub mod notes;
pub mod played;
pub mod playhead;
pub mod song;
mod sound;
pub mod stream;
pub mod trail;
pub mod walk;
pub mod window;
