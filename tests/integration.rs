//! Modular Unified Musical Graph integration test suite covering CLI & `.cadpkg`
//! bundles, `--ctl` & MCP JSON-RPC bridges, radial-chord workflows, Jam/MIDI
//! performance, DSP/routing topologies, and WAV/Take recording.

mod common;

#[path = "integration/audio_recording.rs"]
mod audio_recording;
#[path = "integration/cli.rs"]
mod cli;
#[path = "integration/ctl_bridge.rs"]
mod ctl_bridge;
#[path = "integration/dsp_and_routing.rs"]
mod dsp_and_routing;
#[cfg(feature = "rbs")]
#[path = "integration/external_presets.rs"]
mod external_presets;
#[path = "integration/graph_workflows.rs"]
mod graph_workflows;
#[path = "integration/live_and_midi.rs"]
mod live_and_midi;
