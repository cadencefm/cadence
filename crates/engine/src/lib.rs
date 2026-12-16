//! What plays a compiled score: the voices of its racks and their mixing.
//!
//! Everything here runs on the audio thread or is built to be handed to it: no
//! allocation, no lock and no panic once a score is playing. It reads the compiled
//! score and never the authored project, and it knows nothing of devices or files.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]
mod frames;
mod lanes;
pub mod live;
mod mixing;
pub mod modular_voice;
pub mod player;
pub mod render;
pub mod scheduler;
pub mod voices;

#[cfg(test)]
cadence_testkit::install_heap_probe!();
