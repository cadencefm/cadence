//! Pure musical graph domain, score evaluation, DSP primitives, sample codecs,
//! and bounded persistence for Cadence.
pub mod assets;
pub mod bundle;
pub mod config;
pub mod dsp;
pub mod eval;
pub mod filter_patterns;
pub mod graph;
pub mod midi_map;
pub mod mixer;
pub mod music;
pub mod rack;
pub mod runtime;
pub mod sampler;
pub mod score;
pub mod store;
pub mod take;

pub use graph::{normalize_choice_token, ChoiceEnum};
