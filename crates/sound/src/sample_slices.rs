//! Slice markers of a sample: which lie inside a crop, and the regions they cut it into.

use crate::sampler::SampleSlice;

/// A marker's playback span and location in the sampler's full cue list.
/// Cropping changes visible numbering without changing the authored index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliceMarker<'a> {
    pub index: usize,
    pub start_frame: usize,
    pub end_frame: usize,
    pub label: Option<&'a str>,
}

/// Borrow the normalized markers inside a half-open crop. Unlike playback,
/// editing an unmarked crop must never manufacture a cue at the crop start.
pub fn slice_markers(
    slices: &[SampleSlice],
    start_frame: usize,
    end_frame: usize,
) -> impl Iterator<Item = SliceMarker<'_>> + Clone {
    slices
        .iter()
        .enumerate()
        .filter_map(move |(index, marker)| {
            if !(start_frame..end_frame).contains(&marker.frame) {
                return None;
            }
            let end = slices
                .get(index + 1)
                .map_or(end_frame, |next| next.frame.min(end_frame));
            (end > marker.frame).then_some(SliceMarker {
                index,
                start_frame: marker.frame,
                end_frame: end,
                label: marker.label.as_deref(),
            })
        })
}

/// Playback regions cover the crop as one span when it contains no markers.
pub fn slice_regions(
    slices: &[SampleSlice],
    start_frame: usize,
    end_frame: usize,
) -> Vec<(usize, usize, Option<&str>)> {
    let mut regions: Vec<_> = slice_markers(slices, start_frame, end_frame)
        .map(|marker| (marker.start_frame, marker.end_frame, marker.label))
        .collect();
    if regions.is_empty() && start_frame < end_frame {
        regions.push((start_frame, end_frame, None));
    }
    regions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cropped_markers_keep_their_source_indices_and_unmarked_audio_still_plays() {
        let markers = [0, 100, 200, 300].map(|frame| SampleSlice::new(frame, None));
        let visible: Vec<_> = slice_markers(&markers, 100, 300)
            .map(|m| (m.index, m.start_frame, m.end_frame))
            .collect();
        assert_eq!(visible, [(1, 100, 200), (2, 200, 300)]);
        assert_eq!(slice_markers(&markers, 4, 99).count(), 0);
        assert_eq!(slice_regions(&markers, 4, 99), [(4, 99, None)]);
        assert!(slice_regions(&markers, 100, 100).is_empty());
    }
    #[test]
    fn grid_slicer_and_slice_regions_partition_window_cleanly() {
        let sr = 48_000;
        let audio: Vec<f32> = (0..4_800)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let grid = detect_grid_slices(0, 4_800, 4, &audio, None, sr, true);
        assert_eq!(grid.len(), 4);
        assert_eq!(grid[0], 0);
        // Interior grid boundaries snapped near zero crossings (~1200, ~2400, ~3600).
        for &f in &grid[1..] {
            assert!(
                audio[f].abs() < 0.08,
                "grid slice {f} not near zero: {}",
                audio[f]
            );
        }

        let slices: Vec<SampleSlice> = grid
            .iter()
            .enumerate()
            .map(|(i, &frame)| SampleSlice {
                frame,
                label: Some(format!("Hit {}", i + 1)),
            })
            .collect();
        let regions = slice_regions(&slices, 0, 4_800);
        assert_eq!(regions.len(), 4);
        assert_eq!(regions[0].0, 0);
        assert_eq!(regions[3].1, 4_800);
        assert_eq!(regions[0].2, Some("Hit 1"));
    }
}
