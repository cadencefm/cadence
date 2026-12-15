//! A waveform as it is drawn: the peaks and loudness of a sample's frames gathered into
//! bins, and a recorder that gathers them while audio is being captured.

use crate::finite::sanitize_sample;
use crate::gain::stereo_mid;

/// Bounded, O(1)-per-frame hierarchical peak accumulator for live hardware input recording.
///
/// Streams arbitrary recording lengths into at most `max_bins` `(min, max)` waveform bins
/// by coalescing adjacent bin pairs and doubling `frames_per_bin` whenever capacity fills,
/// guaranteeing O(new_frames) CPU per UI poll and strictly bounded memory.
#[derive(Clone, Debug)]
pub struct LivePeakRecorder {
    max_bins: usize,
    frames_per_bin: usize,
    bins: Vec<(f32, f32)>,
    cur_min: f32,
    cur_max: f32,
    cur_count: usize,
    total_frames: u64,
}

impl LivePeakRecorder {
    pub fn new(max_bins: usize, initial_frames_per_bin: usize) -> Self {
        let cap = max_bins.max(8);
        Self {
            max_bins: cap,
            frames_per_bin: initial_frames_per_bin.max(1),
            bins: Vec::with_capacity(cap),
            cur_min: 0.0,
            cur_max: 0.0,
            cur_count: 0,
            total_frames: 0,
        }
    }

    pub fn clear(&mut self, initial_frames_per_bin: usize) {
        self.frames_per_bin = initial_frames_per_bin.max(1);
        self.bins.clear();
        self.cur_min = 0.0;
        self.cur_max = 0.0;
        self.cur_count = 0;
        self.total_frames = 0;
    }

    pub fn total_frames(&self) -> u64 {
        self.total_frames
    }

    pub fn frames_per_bin(&self) -> usize {
        self.frames_per_bin
    }

    /// Push newly captured stereo frames in O(frames.len()) time.
    pub fn push_stereo(&mut self, frames: &[[f32; 2]]) {
        for &frame in frames {
            let m = stereo_mid(frame);
            if self.cur_count == 0 {
                self.cur_min = m.min(0.0);
                self.cur_max = m.max(0.0);
            } else {
                self.cur_min = self.cur_min.min(m);
                self.cur_max = self.cur_max.max(m);
            }
            self.cur_count += 1;
            self.total_frames = self.total_frames.saturating_add(1);
            if self.cur_count >= self.frames_per_bin {
                if self.bins.len() >= self.max_bins {
                    self.coalesce_half();
                }
                self.bins.push((self.cur_min, self.cur_max));
                self.cur_min = 0.0;
                self.cur_max = 0.0;
                self.cur_count = 0;
            }
        }
    }

    fn coalesce_half(&mut self) {
        let pairs = self.bins.len() / 2;
        let trailing = (!self.bins.len().is_multiple_of(2))
            .then(|| self.bins.last().copied())
            .flatten();
        for i in 0..pairs {
            let (Some(&a), Some(&b)) = (self.bins.get(i * 2), self.bins.get(i * 2 + 1)) else {
                break;
            };
            if let Some(slot) = self.bins.get_mut(i) {
                *slot = (a.0.min(b.0), a.1.max(b.1));
            }
        }
        if let Some(tail) = trailing {
            if let Some(slot) = self.bins.get_mut(pairs) {
                *slot = tail;
            }
            self.bins.truncate(pairs + 1);
        } else {
            self.bins.truncate(pairs);
        }
        self.frames_per_bin = self.frames_per_bin.saturating_mul(2);
    }

    /// Snapshot current waveform peaks including any partial trailing bin so initial
    /// recording frames appear immediately.
    pub fn snapshot_peaks(&self) -> Vec<(f32, f32)> {
        let mut out = self.bins.clone();
        if self.cur_count > 0 && out.len() < self.max_bins {
            out.push((self.cur_min, self.cur_max));
        }
        out
    }
}

/// Compute `(min, max)` mono-summed peak bins and per-bin RMS envelopes over `[start_frame, end_frame)`
/// for zoomed waveform rendering at any zoom level. Both are as loud as the sample is,
/// over full scale too.
pub fn compute_waveform_peaks_and_rms_window(
    left: &[f32],
    right: Option<&[f32]>,
    start_frame: usize,
    end_frame: usize,
    max_bins: usize,
) -> (Vec<(f32, f32)>, Vec<f32>) {
    let total = left.len();
    if total == 0 || max_bins == 0 {
        return (Vec::new(), Vec::new());
    }
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let span = end - start;
    let bins = max_bins.min(span).max(1);
    let mut peaks = Vec::with_capacity(bins);
    let mut rms = Vec::with_capacity(bins);
    for b in 0..bins {
        let s = start + b * span / bins;
        let e = (start + (b + 1) * span / bins).max(s + 1).min(end);
        let mut lo = 0.0_f32;
        let mut hi = 0.0_f32;
        let mut sum_sq = 0.0_f64;
        for i in s..e {
            let mono = mono_at(left, right, i);
            lo = lo.min(mono);
            hi = hi.max(mono);
            let m = f64::from(mono);
            sum_sq += m * m;
        }
        peaks.push((lo, hi));
        let mean_sq = sum_sq / (e - s).max(1) as f64;
        rms.push(mean_sq.sqrt() as f32);
    }
    (peaks, rms)
}

/// Compute `(min, max)` mono-summed peak bins over the frame range `[start_frame, end_frame)`
/// for crisp zoomed waveform rendering at any zoom level.
pub fn compute_waveform_peaks_window(
    left: &[f32],
    right: Option<&[f32]>,
    start_frame: usize,
    end_frame: usize,
    max_bins: usize,
) -> Vec<(f32, f32)> {
    compute_waveform_peaks_and_rms_window(left, right, start_frame, end_frame, max_bins).0
}

/// A frame of a sample as heard in mono: the mid of its two channels, or its one channel.
/// A frame past the end of the sample is silence, and a sample that is not a number is
/// silence.
#[inline]
pub(crate) fn mono_at(left: &[f32], right: Option<&[f32]>, index: usize) -> f32 {
    let l = left.get(index).copied().unwrap_or(0.0);
    match right {
        Some(r) => stereo_mid([l, r.get(index).copied().unwrap_or(l)]),
        None => sanitize_sample(l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoomed_peak_window_resolves_local_transient() {
        let mut audio = vec![0.0_f32; 2_000];
        audio[1_500] = 0.9;
        audio[1_501] = -0.8;
        let zoomed = compute_waveform_peaks_window(&audio, None, 1_400, 1_600, 100);
        assert_eq!(zoomed.len(), 100);
        assert!(zoomed.iter().any(|&(lo, hi)| hi >= 0.89 && lo <= -0.79));
    }

    #[test]
    fn live_peak_recorder_stays_bounded_and_preserves_extremes_across_coalescing() {
        let mut rec = LivePeakRecorder::new(64, 16);
        let mut chunk = vec![[0.1_f32, 0.1_f32]; 10_000];
        chunk[4_321] = [0.95, 0.95];
        chunk[7_777] = [-0.88, -0.88];
        rec.push_stereo(&chunk[..3_000]);
        rec.push_stereo(&chunk[3_000..]);
        assert_eq!(rec.total_frames(), 10_000);
        let peaks = rec.snapshot_peaks();
        assert!(peaks.len() <= 64, "peaks must stay bounded by max_bins");
        assert!(peaks.len() >= 16);
        assert!(peaks.iter().any(|&(_, hi)| (hi - 0.95).abs() < 1e-4));
        assert!(peaks.iter().any(|&(lo, _)| (lo + 0.88).abs() < 1e-4));
    }

    #[test]
    fn a_sample_over_full_scale_is_drawn_as_loud_as_it_is() {
        let loud = [2.0_f32, -2.0, 2.0, -2.0];
        let (peaks, rms) = compute_waveform_peaks_and_rms_window(&loud, None, 0, 4, 1);
        assert_eq!(peaks, vec![(-2.0, 2.0)]);
        assert_eq!(rms, vec![2.0]);
    }

    #[test]
    fn a_sample_that_is_not_a_number_is_drawn_as_silence() {
        let mut mono = vec![0.0_f32; 4_800];
        mono[1_000] = f32::NAN;
        mono[1_001] = f32::INFINITY;
        mono[2_400] = 0.9;
        mono[2_401] = -0.8;

        let peaks = compute_waveform_peaks_window(&mono, None, 0, mono.len(), 32);
        assert!(peaks
            .iter()
            .all(|&(lo, hi)| lo.is_finite() && hi.is_finite()));
        assert_eq!(peaks[6], (0.0, 0.0));
    }
}
