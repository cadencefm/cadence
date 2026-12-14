//! Musical primitives: time and meter, tempo, notes as written, pitch, chords
//! and scales. Both the authored project and the compiled score are built from
//! these, and neither is known here.

pub mod bars;
pub mod chord;
pub mod curve;
pub mod event;
pub mod key;
pub mod pitch;
pub mod scale;
pub mod tempo;
pub mod time;

#[cfg(test)]
mod tests;
