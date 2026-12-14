//! The voices that play a score's notes, the notes played by hand, and whatever is
//! tried out: a pool of them, each a zone's voice shaped by its instrument.
//!
//! A voice knows the rack and the zone it sounds by their identities, and finds
//! them in the sound it is handed each time. A sound written anew is taken up with
//! [`Pool::rewritten`].

mod block;
mod given;
mod keys;
mod pool;
mod shaping;
mod voice;

pub use block::Block;
pub use pool::{Now, Played, Pool, Watch, VOICES};

#[cfg(test)]
pub(crate) mod fixture;

#[cfg(test)]
mod tests;
