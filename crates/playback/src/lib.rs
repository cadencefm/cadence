//! The contract between deciding what plays and playing it: the compiled score, the
//! sound it is played with, the timeline that says which step of the song the
//! transport is at, and the link a session holds to whatever is playing.

pub mod link;
pub mod moving;
pub mod samples;
pub mod score;
pub mod sound;
pub mod timeline;
