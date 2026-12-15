//! The contract between deciding what plays and playing it: the compiled score, the
//! sound it is played with, the timeline that says which step of the song the
//! transport is at, and the link a session holds to whatever is playing.
//!
//! The audio thread reads what is here, so nothing in it stops the program.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

pub mod link;
pub mod moving;
pub mod samples;
pub mod score;
pub mod sound;
pub mod timeline;

#[cfg(test)]
cadence_testkit::install_heap_probe!();
