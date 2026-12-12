//! Bounded waveform envelopes shared by tiles viewing the same decoded audio.
use cadence_core::dsp::{compute_waveform_peaks_and_rms_window, compute_waveform_peaks_window};
use cadence_core::sampler::SampleData;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Weak};

const DETAIL_BINS: usize = 512;
const OVERVIEW_BINS: usize = 160;

#[derive(Clone)]
pub(crate) struct Waveform {
    pub(crate) peaks: Arc<[(f32, f32)]>,
    pub(crate) rms: Arc<[f32]>,
    pub(crate) overview: Arc<[(f32, f32)]>,
}

struct Window {
    // A reload with identical length still has a different allocation. Keep
    // only a weak reference so evicting the sample releases its PCM immediately.
    sample: Weak<SampleData>,
    frames: Range<usize>,
    waveform: Waveform,
}

#[derive(Default)]
pub(super) struct Waveforms {
    windows: RefCell<VecDeque<Window>>,
}

impl Waveforms {
    pub(super) fn project(&self, sample: &Arc<SampleData>, frames: Range<usize>) -> Waveform {
        let identity = Arc::downgrade(sample);
        let same_sample = |entry: &Window| entry.sample.ptr_eq(&identity);
        let mut windows = self.windows.borrow_mut();
        if let Some(hit) = windows
            .iter()
            .position(|entry| same_sample(entry) && entry.frames == frames)
            .and_then(|index| windows.remove(index))
        {
            let result = hit.waveform.clone();
            windows.push_back(hit);
            return result;
        }

        let (peaks, rms) = compute_waveform_peaks_and_rms_window(
            &sample.left,
            sample.right.as_deref(),
            frames.start,
            frames.end,
            DETAIL_BINS,
        );
        let overview = match windows.iter().find(|entry| same_sample(entry)) {
            Some(entry) => Arc::clone(&entry.waveform.overview),
            None if sample.peaks.len() <= OVERVIEW_BINS => Arc::from(sample.peaks.as_ref()),
            None => Arc::from(compute_waveform_peaks_window(
                &sample.left,
                sample.right.as_deref(),
                0,
                sample.frames,
                OVERVIEW_BINS,
            )),
        };
        let waveform = Waveform {
            peaks: peaks.into(),
            rms: rms.into(),
            overview,
        };
        if windows.len() >= crate::layout::MAX_TILES {
            windows.pop_front();
        }
        windows.push_back(Window {
            sample: identity,
            frames,
            waveform: waveform.clone(),
        });
        waveform
    }
}
