//! Offline edits of a sample's buffers: trimming, normalising, reversing and fading
//! them, and taking a voice rendered offline as a sample.

use crate::fade::{hann_fade_in, hann_fade_out};
use crate::finite::sanitize_sample;
use crate::level::{db_to_lin, lin_to_db};
use std::fmt;

/// The offline edit a buffer was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferEdit {
    Trim,
    Normalize,
    Reverse,
    Fade,
}

/// Why an offline buffer operation produced nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BufferError {
    Empty(BufferEdit),
    ChannelLengthMismatch,
    NonFiniteTarget,
    Silent,
    VoiceSilent,
    VoiceTrimmedToNothing,
    VoiceNotFinite,
    VoiceOverFullScale { peak: f32 },
}

impl fmt::Display for BufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty(edit) => {
                let verb = match edit {
                    BufferEdit::Trim => "trim",
                    BufferEdit::Normalize => "normalize",
                    BufferEdit::Reverse => "reverse",
                    BufferEdit::Fade => "fade",
                };
                write!(f, "Cannot {verb} an empty sample")
            }
            Self::ChannelLengthMismatch => f.write_str("Stereo channel length mismatch"),
            Self::NonFiniteTarget => f.write_str("Normalize target must be finite"),
            Self::Silent => f.write_str("Sample is silent — cannot normalize"),
            Self::VoiceSilent => f.write_str("Rendered voice produced silence"),
            Self::VoiceTrimmedToNothing => {
                f.write_str("Rendered voice produced an empty trimmed slice")
            }
            Self::VoiceNotFinite => f.write_str("Rendered voice produced non-finite samples"),
            Self::VoiceOverFullScale { peak } => {
                write!(f, "Rendered voice peak {peak:.4} exceeds 0 dBFS")
            }
        }
    }
}

impl std::error::Error for BufferError {}

/// Default peak normalization target (`-0.5 dBFS`, preserving inter-sample headroom).
pub const DEFAULT_NORMALIZE_TARGET_DBFS: f32 = -0.5;
pub const MIN_NORMALIZE_TARGET_DBFS: f32 = -24.0;
pub const MAX_NORMALIZE_TARGET_DBFS: f32 = 0.0;
/// Extract the cropped frame range `[start_frame, end_frame)` into new mono/stereo buffers.
pub fn trim_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
    start_frame: usize,
    end_frame: usize,
) -> Result<(Vec<f32>, Option<Vec<f32>>), BufferError> {
    let total = left.len();
    if total == 0 {
        return Err(BufferError::Empty(BufferEdit::Trim));
    }
    if let Some(r) = right {
        if r.len() != total {
            return Err(BufferError::ChannelLengthMismatch);
        }
    }
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let new_left = left[start..end].to_vec();
    let new_right = right.map(|r| r[start..end].to_vec());
    Ok((new_left, new_right))
}

/// Trimmed, mono-compacted, fade-smoothed voice buffer summary returned by [`extract_trimmed_voice_buffers`].
#[derive(Clone, Debug)]
pub struct TrimmedVoiceBuffers {
    pub left: Vec<f32>,
    /// `None` when stereo L/R difference is below `mono_epsilon`.
    pub right: Option<Vec<f32>>,
    pub peak: f32,
    pub dc_abs: f32,
}

/// Trim leading silence (`onset_threshold`), trailing silence (`tail_threshold_db`),
/// verify sample finiteness and `<= 0 dBFS` peak ceiling, apply a smooth `tail_fade_ms`
/// half-cosine (Hann) tail fade-out, and collapse near-identical stereo channels (`< mono_epsilon`)
/// into mono.
pub fn extract_trimmed_voice_buffers(
    frames: &[[f32; 2]],
    sample_rate: u32,
    onset_threshold: f32,
    tail_threshold_db: f32,
    tail_fade_ms: f64,
    mono_epsilon: f32,
) -> Result<TrimmedVoiceBuffers, BufferError> {
    let fade_frames =
        ((sample_rate.max(1) as f64 * tail_fade_ms / 1000.0).round() as usize).max(16);
    let tail_threshold = db_to_lin(tail_threshold_db);
    let Some(onset) = frames
        .iter()
        .position(|f| f[0].abs().max(f[1].abs()) > onset_threshold)
    else {
        return Err(BufferError::VoiceSilent);
    };
    let last_audible = frames
        .iter()
        .rposition(|f| f[0].abs().max(f[1].abs()) > tail_threshold)
        .unwrap_or(onset);
    let end = (last_audible + 1 + fade_frames).min(frames.len());
    if end <= onset {
        return Err(BufferError::VoiceTrimmedToNothing);
    }

    let slice = &frames[onset..end];
    let mut left: Vec<f32> = Vec::with_capacity(slice.len());
    let mut right: Vec<f32> = Vec::with_capacity(slice.len());
    let mut peak = 0.0_f32;
    let mut max_lr_diff = 0.0_f32;
    let mut sum_l = 0.0_f64;
    let mut sum_r = 0.0_f64;
    for &frame in slice {
        if !(frame[0].is_finite() && frame[1].is_finite()) {
            return Err(BufferError::VoiceNotFinite);
        }
        left.push(frame[0]);
        right.push(frame[1]);
        peak = peak.max(frame[0].abs()).max(frame[1].abs());
        max_lr_diff = max_lr_diff.max((frame[0] - frame[1]).abs());
        sum_l += f64::from(frame[0]);
        sum_r += f64::from(frame[1]);
    }
    if peak > 1.0 {
        return Err(BufferError::VoiceOverFullScale { peak });
    }

    let actual_fade = fade_frames.min(left.len());
    let fade_start = left.len() - actual_fade;
    for i in 0..actual_fade {
        let t = if actual_fade <= 1 {
            1.0_f32
        } else {
            i as f32 / (actual_fade - 1) as f32
        };
        let gain = hann_fade_out(t);
        left[fade_start + i] *= gain;
        right[fade_start + i] *= gain;
    }

    let dc_abs = (sum_l.abs().max(sum_r.abs()) / left.len().max(1) as f64) as f32;
    let is_mono = max_lr_diff < mono_epsilon;
    Ok(TrimmedVoiceBuffers {
        left,
        right: if is_mono { None } else { Some(right) },
        peak,
        dc_abs,
    })
}

/// A normalized copy of a buffer, with the gain that brought its peak to the target.
#[derive(Clone, Debug, PartialEq)]
pub struct Normalized {
    pub left: Vec<f32>,
    pub right: Option<Vec<f32>>,
    pub gain_db: f32,
}

/// Linked stereo/mono peak normalization to `target_dbfs` (`-24.0..=0.0 dBFS`).
/// Digital silence is rejected.
pub fn normalize_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
    target_dbfs: f32,
) -> Result<Normalized, BufferError> {
    let total = left.len();
    if total == 0 {
        return Err(BufferError::Empty(BufferEdit::Normalize));
    }
    if let Some(r) = right {
        if r.len() != total {
            return Err(BufferError::ChannelLengthMismatch);
        }
    }
    if !target_dbfs.is_finite() {
        return Err(BufferError::NonFiniteTarget);
    }
    let target_db = target_dbfs.clamp(MIN_NORMALIZE_TARGET_DBFS, MAX_NORMALIZE_TARGET_DBFS);
    let mut peak = 0.0_f32;
    for &s in left {
        peak = peak.max(sanitize_sample(s).abs());
    }
    if let Some(r) = right {
        for &s in r {
            peak = peak.max(sanitize_sample(s).abs());
        }
    }
    if peak < 1e-6 {
        return Err(BufferError::Silent);
    }
    let target_lin = db_to_lin(target_db);
    let gain = target_lin / peak;
    let gain_db = lin_to_db(gain);
    let new_left = left
        .iter()
        .map(|&s| (sanitize_sample(s) * gain).clamp(-1.0, 1.0))
        .collect();
    let new_right = right.map(|r| {
        r.iter()
            .map(|&s| (sanitize_sample(s) * gain).clamp(-1.0, 1.0))
            .collect()
    });
    Ok(Normalized {
        left: new_left,
        right: new_right,
        gain_db,
    })
}

/// Reverse mono or stereo sample buffers frame-for-frame.
pub fn reverse_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
) -> Result<(Vec<f32>, Option<Vec<f32>>), BufferError> {
    let total = left.len();
    if total == 0 {
        return Err(BufferError::Empty(BufferEdit::Reverse));
    }
    if let Some(r) = right {
        if r.len() != total {
            return Err(BufferError::ChannelLengthMismatch);
        }
    }
    let mut new_left = left.to_vec();
    new_left.reverse();
    let new_right = right.map(|r| {
        let mut nr = r.to_vec();
        nr.reverse();
        nr
    });
    Ok((new_left, new_right))
}

/// Apply a smooth half-cosine (Hann) fade-in or fade-out inside `[start_frame, end_frame)`
/// over `fade_frames` frames, leaving samples outside the fade region untouched.
pub fn fade_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
    start_frame: usize,
    end_frame: usize,
    fade_frames: usize,
    fade_in: bool,
) -> Result<(Vec<f32>, Option<Vec<f32>>), BufferError> {
    let total = left.len();
    if total == 0 {
        return Err(BufferError::Empty(BufferEdit::Fade));
    }
    if let Some(r) = right {
        if r.len() != total {
            return Err(BufferError::ChannelLengthMismatch);
        }
    }
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let span = end - start;
    let fade = fade_frames.clamp(1, span);
    let mut new_left = left.to_vec();
    let mut new_right = right.map(<[f32]>::to_vec);
    let denom = (fade.saturating_sub(1)).max(1) as f32;

    if fade_in {
        for i in 0..fade {
            let g = if fade == 1 {
                0.0
            } else {
                hann_fade_in(i as f32 / denom)
            };
            let idx = start + i;
            new_left[idx] = sanitize_sample(new_left[idx]) * g;
            if let Some(r) = new_right.as_mut() {
                r[idx] = sanitize_sample(r[idx]) * g;
            }
        }
    } else {
        let fade_start = end - fade;
        for i in 0..fade {
            let g = if fade == 1 {
                0.0
            } else {
                hann_fade_out(i as f32 / denom)
            };
            let idx = fade_start + i;
            new_left[idx] = sanitize_sample(new_left[idx]) * g;
            if let Some(r) = new_right.as_mut() {
                r[idx] = sanitize_sample(r[idx]) * g;
            }
        }
    }
    Ok((new_left, new_right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_sample_ops_trim_normalize_reverse_and_fade_accurately() {
        let left = vec![0.1, 0.25, -0.5, 0.25, 0.1, 0.05];
        let right = vec![-0.1, 0.1, 0.2, -0.25, 0.05, -0.02];

        // 1. Trim extracts exact slice.
        let (tl, tr) = trim_sample_buffers(&left, Some(&right), 1, 5).unwrap();
        assert_eq!(tl, vec![0.25, -0.5, 0.25, 0.1]);
        assert_eq!(tr.unwrap(), vec![0.1, 0.2, -0.25, 0.05]);

        // 2. Normalize scales stereo-linked peak to exact target dBFS and rejects silence.
        let Normalized {
            left: nl,
            right: nr,
            gain_db,
        } = normalize_sample_buffers(&left, Some(&right), DEFAULT_NORMALIZE_TARGET_DBFS).unwrap();
        let expected_peak = db_to_lin(DEFAULT_NORMALIZE_TARGET_DBFS);
        let actual_peak = nl
            .iter()
            .chain(nr.as_ref().unwrap().iter())
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        assert!((actual_peak - expected_peak).abs() < 1e-4);
        assert!(gain_db > 5.0);
        assert!(normalize_sample_buffers(&[0.0; 16], None, -0.5).is_err());

        // 3. Reverse round-trips cleanly.
        let (rl, rr) = reverse_sample_buffers(&left, Some(&right)).unwrap();
        assert_eq!(rl[0], left[5]);
        assert_eq!(rl[5], left[0]);
        let (rl2, rr2) = reverse_sample_buffers(&rl, rr.as_deref()).unwrap();
        assert_eq!(rl2, left);
        assert_eq!(rr2.unwrap(), right);

        // 4. Hann fade-in / fade-out hit exact 0.0 and 1.0 endpoints without altering exterior frames.
        let ones = vec![1.0_f32; 12];
        let (fi, _) = fade_sample_buffers(&ones, None, 2, 10, 4, true).unwrap();
        assert_eq!(fi[0], 1.0);
        assert_eq!(fi[1], 1.0);
        assert!(fi[2].abs() < 1e-6);
        assert!((fi[5] - 1.0).abs() < 1e-6);
        assert_eq!(fi[6], 1.0);

        let (fo, _) = fade_sample_buffers(&ones, None, 2, 10, 4, false).unwrap();
        assert_eq!(fo[5], 1.0);
        assert!((fo[6] - 1.0).abs() < 1e-6);
        assert!(fo[9].abs() < 1e-6);
        assert_eq!(fo[10], 1.0);
    }
}
