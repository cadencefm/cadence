//! The contract between deciding what plays and playing it: the compiled score,
//! the timeline, the mixer state, and what the audio side reports back.

pub mod automation;
pub mod capture;
pub mod device;
pub mod midi;
pub mod mixer_state;
pub mod samples;
pub mod score;
pub mod snapshot;
pub mod timeline;
