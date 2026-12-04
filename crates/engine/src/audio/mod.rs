//! Sample-clock unified Eurorack modular Rack synthesis & Hermite stereo Sampler
//! execution, live polyphonic/mono Jam notes (`NoteOn`/`NoteOff`), lock-free sample
//! bank, sub-step frame scheduling, native CPAL output, silent transport, and
//! deterministic WAV export.

mod engine;
mod input;
pub mod render;
mod runtime;
mod scheduler;
mod shared;
mod voice_pool;
mod voices;

pub use render::{
    finalize_recording_wav, render_bounce_wav, render_graph_project, render_graph_project_f32,
    render_graph_project_measure, render_plan_f32, render_plan_measure,
    render_rack_activity_snapshot, render_schedule_f32, render_schedule_measure,
    render_schedule_pcm, render_schedule_report, write_stereo_wav_16bit, write_stereo_wav_24bit,
    RecordedWavStats, RenderChannelReport, RenderEffectReport, RenderReport, RenderSignalReport,
};
pub use runtime::{AudioDeviceChange, AudioRuntime, AudioTapHandle};
pub use shared::{AUDIO_CAPTURE_CAPACITY, AUDIO_TAP_CAPACITY, SCOPE_SAMPLES};
pub use voices::VoiceOrigin;

use anyhow::{bail, ensure, Context, Result};
pub(super) use cadence_core::dsp::step_seconds_at_bpm;
use cadence_core::mixer::{ChannelRef, MAX_CHANNELS};
use cadence_core::music::{EndRule, DEFAULT_BPM};
use cadence_core::runtime::{AudioSnapshot, ChannelMeter, SampleBank, TransportIntent};
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::{ScoreWindow, MAX_INSTRUMENTS};

/// Digital full-scale clipping threshold (`> 1.0` linear, `0 dBFS`).
pub const FLOAT_CLIP_THRESHOLD: f32 = 1.0;
/// Shared peak-hold duration (`1.5 s`) across mixer strip, effect GR, and input meters.
pub(crate) const PEAK_HOLD_SECONDS: f64 = 1.5;
/// Velocity scale applied to live keyboard / pad notes (`0.90` leaves headroom for accents).
pub(super) const LIVE_NOTE_VEL_SCALE: f32 = 0.90;

/// Resolve the effective tempo in BPM at absolute transport step `abs_step`,
/// using `ScoreWindow::bpm_at` for mapped slots and falling back to `score.bpm`.
#[inline]
pub(super) fn bpm_for_step(score: &ScoreWindow, abs_step: u64) -> f64 {
    let raw = match score.step_slot(abs_step) {
        Some(slot) => score.bpm_at(slot),
        None => score.bpm,
    };
    if raw.is_finite() && raw >= 1.0 {
        raw
    } else if score.bpm.is_finite() && score.bpm >= 1.0 {
        score.bpm
    } else {
        DEFAULT_BPM
    }
}

#[cfg(test)]
mod graph_routing_tests;
#[cfg(test)]
mod graph_tests;
#[cfg(test)]
mod tests;
