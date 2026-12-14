//! A sample as a rack plays it: decoded audio, slice markers, and the metadata a file carries about itself.

use cadence_dsp::sampler_voice::{SampleFrames, SampleLoopMode};
use cadence_dsp::slice::MAX_SAMPLE_SLICES;
use std::path::PathBuf;
use std::sync::Arc;

/// One slice / cue marker inside an audio sample (frame offset + optional RIFF `labl` name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleSlice {
    pub frame: usize,
    pub label: Option<String>,
}

/// Strip control characters (`\r`, `\n`, `\t`, NUL, etc.) from external metadata labels
/// so imported slice/zone names always satisfy printable validation invariants.
pub(crate) fn sanitize_printable_label(raw: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut last_was_ctrl_space = false;
    for ch in raw.chars() {
        if ch.is_control() {
            if matches!(ch, '\t' | '\n' | '\r') && !last_was_ctrl_space {
                cleaned.push(' ');
                last_was_ctrl_space = true;
            }
        } else {
            cleaned.push(ch);
            last_was_ctrl_space = false;
        }
    }
    cleaned.trim().chars().take(max_chars).collect()
}

impl SampleSlice {
    pub fn new(frame: usize, label: Option<String>) -> Self {
        let cleaned = label
            .map(|s| sanitize_printable_label(&s, 48))
            .filter(|s| !s.is_empty());
        Self {
            frame,
            label: cleaned,
        }
    }
}

/// Sort, deduplicate, optionally clamp against `frames`, and cap `slices` to `MAX_SAMPLE_SLICES`.
pub fn normalize_slices(slices: &mut Vec<SampleSlice>, frames: Option<usize>) {
    if let Some(total) = frames {
        if total == 0 {
            slices.clear();
            return;
        }
        slices.retain(|s| s.frame < total);
    }
    for s in slices.iter_mut() {
        if let Some(lbl) = s.label.take() {
            let trimmed = sanitize_printable_label(&lbl, 48);
            if !trimmed.is_empty() {
                s.label = Some(trimmed);
            }
        }
    }
    slices.sort_by_key(|s| s.frame);
    let mut deduped: Vec<SampleSlice> = Vec::with_capacity(slices.len().min(MAX_SAMPLE_SLICES));
    for s in slices.drain(..) {
        if let Some(last) = deduped.last_mut() {
            if last.frame == s.frame {
                if last.label.is_none() && s.label.is_some() {
                    last.label = s.label;
                }
                continue;
            }
        }
        if deduped.len() >= MAX_SAMPLE_SLICES {
            break;
        }
        deduped.push(s);
    }
    *slices = deduped;
}

crate::describe_choice! {
    SampleLoopMode {
        Off => ("off", "One-Shot / Off", ["0", "none", "one_shot", "oneshot"]),
        Forward => ("forward", "Forward Loop", ["1", "fwd", "loop"]),
        PingPong => ("ping_pong", "Ping-Pong", ["2", "pingpong", "pp"]),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SampleMetadata {
    pub root_midi: u8,
    /// True when `root_midi` came from embedded RIFF `smpl` or `inst` metadata rather than the default `60`.
    pub has_root: bool,
    pub fine_cents: f32,
    pub low_midi: Option<u8>,
    pub high_midi: Option<u8>,
    pub low_vel: Option<u8>,
    pub high_vel: Option<u8>,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    /// Embedded RIFF `cue ` + `LIST/adtl/labl` slice markers (sorted ascending by frame).
    pub slices: Vec<SampleSlice>,
}

impl Default for SampleMetadata {
    fn default() -> Self {
        Self {
            root_midi: 60,
            has_root: false,
            fine_cents: 0.0,
            low_midi: None,
            high_midi: None,
            low_vel: None,
            high_vel: None,
            loop_mode: SampleLoopMode::Off,
            loop_start: 0,
            loop_end: 0,
            slices: Vec::new(),
        }
    }
}

/// A decoded sample: its audio, where it came from, and what the file says about playing it.
#[derive(Debug)]
pub struct SampleData {
    pub path_label: String,
    pub resolved_path: PathBuf,
    pub name: String,
    /// Channel count of the source file.
    pub channels: u8,
    pub audio: SampleFrames,
    /// Precomputed `(min, max)` envelope for drawing the waveform.
    pub peaks: Box<[(f32, f32)]>,
    pub meta: SampleMetadata,
}

/// Off-timeline preview playback spec for a full sample, cropped region, or slice.
#[derive(Clone, Debug)]
pub struct SamplePreview {
    pub sample: Arc<SampleData>,
    pub sample_start: usize,
    pub sample_end: usize,
    pub root_midi: u8,
    pub coarse_semitones: i16,
    pub fine_cents: f32,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub loop_xfade_ms: f32,
    pub level: f32,
}

impl SamplePreview {
    /// Preview the entire sample as a clean one-shot at its embedded root pitch.
    pub fn full(sample: Arc<SampleData>) -> Self {
        let frames = sample.audio.frames();
        let root_midi = sample.meta.root_midi.min(127);
        let (fine_min, fine_max) = crate::rack::ModuleParam::Fine.range();
        let fine_cents =
            cadence_dsp::math::sanitize_clamp_f32(sample.meta.fine_cents, fine_min, fine_max, 0.0);
        Self {
            sample,
            sample_start: 0,
            sample_end: frames,
            root_midi,
            coarse_semitones: 0,
            fine_cents,
            loop_mode: SampleLoopMode::Off,
            loop_start: 0,
            loop_end: frames,
            loop_xfade_ms: 0.0,
            level: 1.0,
        }
    }

    /// Preview a specific frame region `[start, end)` (e.g. a single slice) as a clean one-shot.
    pub fn region(sample: Arc<SampleData>, start: usize, end: usize) -> Self {
        let frames = sample.audio.frames();
        let mut spec = Self::full(sample);
        if frames > 0 {
            let s = start.min(frames.saturating_sub(1));
            let e = end.clamp(s + 1, frames);
            spec.sample_start = s;
            spec.sample_end = e;
            spec.loop_start = s;
            spec.loop_end = e;
        }
        spec
    }
}

/// Parse an embedded scientific pitch token (`C4`, `F#3`, `Db5`, `A#2ogg`, `C-1`, etc.)
/// from a sample filename or label without false positives on words (`Cello`, `Brass`)
/// or bare track/index numbers (`(1)`, `Take_2`, `A440`).
pub fn parse_filename_midi(name: &str) -> Option<u8> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    if base.is_empty() {
        return None;
    }
    let stem = strip_audio_ext_dot(base);
    let chunks: Vec<&str> = stem
        .split([' ', '_', '.', '(', ')', '[', ']'])
        .filter(|s| !s.is_empty())
        .collect();
    for &chunk in chunks.iter().rev() {
        if let Some(midi) = parse_note_chunk(chunk) {
            return Some(midi);
        }
    }
    None
}

fn parse_note_chunk(chunk: &str) -> Option<u8> {
    if let Some(m) = parse_exact_note_token(chunk) {
        return Some(m);
    }
    let parts: Vec<&str> = chunk.split('-').collect();
    if parts.len() <= 1 {
        return None;
    }
    let mut i = parts.len();
    while i > 0 {
        i -= 1;
        // Handle negative octave `-1` (e.g. `Bass-C-1` or `C#-1`).
        if parts[i] == "1" && i > 0 {
            let combined = format!("{}-1", parts[i - 1]);
            if let Some(m) = parse_exact_note_token(&combined) {
                return Some(m);
            }
        }
        if let Some(m) = parse_exact_note_token(parts[i]) {
            return Some(m);
        }
    }
    None
}

fn strip_audio_ext_dot(name: &str) -> &str {
    if let Some((stem, ext)) = name.rsplit_once('.') {
        if !stem.is_empty()
            && SUPPORTED_SAMPLE_EXTENSIONS
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
        {
            return stem;
        }
    }
    name
}

/// Authoritative list of supported audio sample file extensions (ordered longest-first so
/// suffix stripping matches `"aiff"` before `"aif"`).
pub const SUPPORTED_SAMPLE_EXTENSIONS: &[&str] =
    &["aiff", "flac", "wav", "ogg", "mp3", "aif", "wv"];

fn parse_exact_note_token(raw: &str) -> Option<u8> {
    let tok = strip_glued_audio_suffix(raw.trim());
    crate::note::parse_scientific_pitch(tok, true)
}

fn strip_glued_audio_suffix(tok: &str) -> &str {
    let lower = tok.to_ascii_lowercase();
    for &suffix in SUPPORTED_SAMPLE_EXTENSIONS {
        if lower.ends_with(suffix) && tok.len() > suffix.len() {
            let prefix = &tok[..tok.len() - suffix.len()];
            if prefix.chars().last().is_some_and(|c| c.is_ascii_digit()) {
                return prefix;
            }
        }
    }
    tok
}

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
    use cadence_dsp::slice::detect_grid_slices;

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
