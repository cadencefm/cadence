//! Real-time Eurorack modular DSP synthesis, sampler voices, mixer engine, audio output, WAV export, and MIDI.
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
pub mod audio;
pub mod midi;
pub mod mix_engine;
pub mod modular_voice;

#[cfg(test)]
pub(crate) mod test_fixtures;
