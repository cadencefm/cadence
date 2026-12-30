use super::{
    checked_sample_count, normalize_slices, SampleData, SampleLoopMode, SampleMetadata,
    MAX_DECODED_SAMPLES, PEAK_BINS, SAMPLE_RATES,
};
use crate::dsp::math::{sanitize_sample_f64, MAX_SAMPLE_MAGNITUDE};
use anyhow::{ensure, Result};
use std::{path::PathBuf, sync::Arc};

/// Codecs supply interleaved samples in their native representation. Only this
/// buffer converts them to the finite, planar signal used for analysis and playback.
#[derive(Debug)]
pub(super) struct DecodedPcm {
    sample_rate: u32,
    channels: usize,
    left: Vec<f32>,
    right: Option<Vec<f32>>,
}

impl DecodedPcm {
    pub(super) fn new(sample_rate: u32, channels: usize) -> Result<Self> {
        ensure!(
            SAMPLE_RATES.contains(&sample_rate),
            "Unsupported sample rate {sample_rate} Hz"
        );
        ensure!(channels > 0, "Sample has no channels");
        Ok(Self {
            sample_rate,
            channels,
            left: Vec::new(),
            right: (channels > 1).then(Vec::new),
        })
    }

    /// Preflight the full source layout before allocating packet storage.
    pub(super) fn check_packet(
        &self,
        rate: u32,
        channels: usize,
        frames: usize,
        limit: usize,
    ) -> Result<()> {
        ensure!(
            (self.sample_rate, self.channels) == (rate, channels),
            "Sample changes channel count or sample rate within its stream"
        );
        checked_sample_count(
            self.left.len().saturating_mul(channels),
            frames,
            channels,
            limit,
        )?;
        Ok(())
    }

    pub(super) fn append<T: Copy>(
        &mut self,
        samples: &[T],
        to_float: impl Fn(T) -> f64,
    ) -> Result<()> {
        let convert = |raw| -> Result<f32> {
            let value = sanitize_sample_f64(to_float(raw));
            ensure!(
                value.abs() <= f64::from(MAX_SAMPLE_MAGNITUDE),
                "Sample amplitude exceeds +120 dBFS"
            );
            Ok(value as f32)
        };
        ensure!(
            samples.len().is_multiple_of(self.channels),
            "Incomplete sample frame"
        );
        let frames = samples.chunks_exact(self.channels);
        checked_sample_count(
            self.left.len().saturating_mul(self.channels),
            frames.len(),
            self.channels,
            MAX_DECODED_SAMPLES,
        )?;
        self.left.reserve(frames.len());
        if let Some(right) = &mut self.right {
            right.reserve(frames.len());
            for frame in frames {
                let [l, r] = [convert(frame[0])?, convert(frame[1])?];
                self.left.push(l);
                right.push(r);
            }
        } else {
            for &sample in samples {
                self.left.push(convert(sample)?);
            }
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        name: String,
        path_label: String,
        resolved_path: PathBuf,
        mut meta: SampleMetadata,
    ) -> Result<Arc<SampleData>> {
        let Self {
            sample_rate,
            left,
            right,
            ..
        } = self;
        let frames = left.len();
        ensure!(frames > 0, "Sample contains zero frames");
        if meta.loop_mode != SampleLoopMode::Off {
            meta.loop_end = meta.loop_end.min(frames);
            meta.loop_start = meta.loop_start.min(meta.loop_end.saturating_sub(1));
            if meta.loop_end <= meta.loop_start {
                meta.loop_mode = SampleLoopMode::Off;
            }
        }
        normalize_slices(&mut meta.slices, Some(frames));
        let peaks = crate::dsp::compute_waveform_peaks_window(
            &left,
            right.as_deref(),
            0,
            frames,
            PEAK_BINS,
        );
        let channels = if right.is_some() { 2 } else { 1 };
        Ok(Arc::new(SampleData {
            path_label,
            resolved_path,
            name,
            sample_rate,
            channels,
            frames,
            left: left.into_boxed_slice(),
            right: right.map(Vec::into_boxed_slice),
            peaks: peaks.into_boxed_slice(),
            meta,
        }))
    }
}
