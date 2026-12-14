//! The evaluator, compiler and trace: an authored project to a compiled score.

pub mod arrangement;
mod compile;
pub mod evaluate;
mod evaluator;
mod events;
mod freeze;
mod live;
pub mod playhead;
mod trace;

#[cfg(test)]
mod tests;
