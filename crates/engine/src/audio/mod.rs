//! Sample-clock unified Eurorack modular Rack synthesis & Hermite stereo Sampler
//! execution, live polyphonic/mono Jam notes (`NoteOn`/`NoteOff`), lock-free sample
//! bank, sub-step frame scheduling, native CPAL output, silent transport, and
//! deterministic WAV export.

#[cfg(test)]
mod capacity;
mod capture;
mod engine;
mod input;
pub mod render;
mod runtime;
mod scheduler;
mod shared;
mod voice_pool;
mod voices;

pub use render::{
    finalize_recording_wav, render_bounce_wav, render_measure_report,
    render_rack_activity_snapshot, render_schedule_f32, render_schedule_measure,
    render_schedule_pcm, render_schedule_report, render_schedule_segments_f32,
    render_schedule_segments_measure, render_schedule_segments_pcm,
    render_schedule_segments_report, render_stems_with_grooves_and_samples_report,
    render_stems_with_samples_report, render_wav_with_samples, render_wav_with_samples_report,
    write_stereo_wav_16bit, RecordedWavStats, RenderEffectReport, RenderRackReport, RenderReport,
    RenderSignalReport, RenderedFile, StemExportSummary, WavOutput,
};
pub use runtime::{
    probe_audio_device_change, AudioDeviceChange, AudioHotplugProbeSpec, AudioRuntime,
    AudioTapHandle,
};
pub use shared::{build_sample_bank, AUDIO_CAPTURE_CAPACITY, AUDIO_TAP_CAPACITY};

use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::load_project_samples;
use cadence_core::mixer::{RackRef, RackRole, MAX_RACK_SLOTS, MAX_VOICE_RACKS};
use cadence_core::music::EndRule;
use cadence_core::rack::RackAudition;
use cadence_core::runtime::{AudioSnapshot, RackMeter, SampleBank, TransportIntent};
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::ScoreWindow;

/// Resolve an authored identity into the current dense voice rack table.
fn voice_rack_index(score: &ScoreWindow, id: u64) -> Option<usize> {
    let index = score.rack_index(id)?;
    score.racks.get(index)?.voice().map(|_| index)
}

/// Resolve the effective tempo in BPM at absolute transport step `abs_step`,
/// using `ScoreWindow::bpm_at` for mapped slots and falling back to `score.bpm`.
#[inline]
pub(super) fn bpm_for_step(score: &ScoreWindow, abs_step: u64) -> f64 {
    let raw = match score.step_slot(abs_step) {
        Some(slot) => score.bpm_at(slot),
        None => score.bpm,
    };
    if raw.is_finite() && raw > 0.0 {
        cadence_core::dsp::sanitize_bpm(raw)
    } else {
        cadence_core::dsp::sanitize_bpm(score.bpm)
    }
}

/// Duration in seconds of one 16th-note step at `bpm` BPM.
#[inline]
pub(super) fn step_seconds_for_bpm(bpm: f64) -> f64 {
    cadence_core::dsp::step_seconds_at_bpm(bpm)
}

#[cfg(test)]
mod tests;
