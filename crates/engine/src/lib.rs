//! What plays a compiled score: the voices of its racks, their mixing, and the audio
//! and MIDI devices they reach.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable
    )
)]
pub mod modular_voice;
pub mod scheduler;
pub mod voices;

#[cfg(test)]
mod heap_probe;
