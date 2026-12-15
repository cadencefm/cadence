//! Offline edits of a sample's buffers: trimming, normalising, reversing and fading
//! them, and taking a voice rendered offline as a sample. Each makes new buffers, or
//! says which edit made none and what was wrong.

use crate::fade::{hann_fade_in, hann_fade_out};
use crate::finite::sanitize_sample;
use crate::level::{db_to_lin, lin_to_db, LIN_FLOOR};

/// The offline edit a buffer was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferEdit {
    /// Keeping a range of its frames.
    Trim,
    /// Bringing its peak to a level.
    Normalize,
    /// Turning it back to front.
    Reverse,
    /// Fading a range of it in or out.
    Fade,
    /// Taking a voice rendered offline as a sample.
    Render,
}

/// What was wrong with what an edit was handed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BufferFault {
    /// It holds no frames.
    Empty,
    /// Its two channels hold different numbers of frames.
    ChannelLengths { left: usize, right: usize },
    /// The level its peak was to be brought to is not a number.
    TargetNotFinite,
    /// Nothing in it is louder than silence: for a render, no frame is louder than the
    /// onset threshold; for a normalization, its peak is no louder than the level that
    /// counts as silence.
    Silent,
    /// A sample in what it keeps is not a number, or has no end.
    NotFinite,
    /// Its peak is over full scale.
    OverFullScale { peak: f32 },
}

/// Why an offline edit made nothing: which edit, and what was wrong. It carries the
/// facts only; whatever shows it to a musician words it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BufferError {
    pub edit: BufferEdit,
    pub fault: BufferFault,
}

/// Default peak normalization target (`-0.5 dBFS`, preserving inter-sample headroom).
pub const DEFAULT_NORMALIZE_TARGET_DBFS: f32 = -0.5;
pub const MIN_NORMALIZE_TARGET_DBFS: f32 = -24.0;
pub const MAX_NORMALIZE_TARGET_DBFS: f32 = 0.0;

/// How many frames a buffer `edit` is asked of holds: some, in channels of one length.
fn frames_of(edit: BufferEdit, left: &[f32], right: Option<&[f32]>) -> Result<usize, BufferError> {
    let total = left.len();
    let fault = match right {
        _ if total == 0 => BufferFault::Empty,
        Some(r) if r.len() != total => BufferFault::ChannelLengths {
            left: total,
            right: r.len(),
        },
        _ => return Ok(total),
    };
    Err(BufferError { edit, fault })
}

/// Fades `samples` along a raised cosine over their whole length: in, from silence at
/// the first up to where they are at the last, or out, from where they are at the first
/// down to silence at the last. A fade one frame long is that frame silenced.
fn fade_in_place(samples: &mut [f32], fade_in: bool) {
    let frames = samples.len();
    let last = frames.saturating_sub(1).max(1) as f32;
    for (i, sample) in samples.iter_mut().enumerate() {
        let gain = match (frames, fade_in) {
            (1, _) => 0.0,
            (_, true) => hann_fade_in(i as f32 / last),
            (_, false) => hann_fade_out(i as f32 / last),
        };
        *sample = sanitize_sample(*sample) * gain;
    }
}

/// Extract the cropped frame range `[start_frame, end_frame)` into new mono/stereo buffers.
pub fn trim_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
    start_frame: usize,
    end_frame: usize,
) -> Result<(Vec<f32>, Option<Vec<f32>>), BufferError> {
    let total = frames_of(BufferEdit::Trim, left, right)?;
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let new_left = left.get(start..end).unwrap_or(&[]).to_vec();
    let new_right = right.map(|r| r.get(start..end).unwrap_or(&[]).to_vec());
    Ok((new_left, new_right))
}

/// Trimmed, mono-compacted, fade-smoothed voice buffer summary returned by [`extract_trimmed_voice_buffers`].
#[derive(Clone, Debug, PartialEq)]
pub struct TrimmedVoiceBuffers {
    pub left: Vec<f32>,
    /// `None` when stereo L/R difference is below `mono_epsilon`.
    pub right: Option<Vec<f32>>,
    pub peak: f32,
    pub dc_abs: f32,
}

/// Trim leading silence (`onset_threshold`), trailing silence (`tail_threshold_db`),
/// verify sample finiteness and `<= 0 dBFS` peak ceiling, fade the tail out along a
/// raised cosine over `tail_fade_ms` past the last frame above the tail threshold, and
/// collapse near-identical stereo channels (`< mono_epsilon`) into mono. Nothing else
/// changes what was rendered: asked for no fade, the tail is cut at its last frame above
/// the tail threshold.
pub fn extract_trimmed_voice_buffers(
    frames: &[[f32; 2]],
    sample_rate: u32,
    onset_threshold: f32,
    tail_threshold_db: f32,
    tail_fade_ms: f64,
    mono_epsilon: f32,
) -> Result<TrimmedVoiceBuffers, BufferError> {
    let fault = |fault| BufferError {
        edit: BufferEdit::Render,
        fault,
    };
    let fade_frames = (sample_rate.max(1) as f64 * tail_fade_ms / 1000.0).round() as usize;
    let tail_threshold = db_to_lin(tail_threshold_db);
    let Some(onset) = frames
        .iter()
        .position(|f| f[0].abs().max(f[1].abs()) > onset_threshold)
    else {
        return Err(fault(BufferFault::Silent));
    };
    // At or after the onset, so the voice is never empty: the onset is above a lower
    // tail threshold, and a frame above a higher one is above the onset threshold.
    let last_audible = frames
        .iter()
        .rposition(|f| f[0].abs().max(f[1].abs()) > tail_threshold)
        .unwrap_or(onset);
    let end = last_audible
        .saturating_add(1)
        .saturating_add(fade_frames)
        .min(frames.len());

    let Some(slice) = frames.get(onset..end) else {
        return Err(fault(BufferFault::Silent));
    };
    let mut left: Vec<f32> = Vec::with_capacity(slice.len());
    let mut right: Vec<f32> = Vec::with_capacity(slice.len());
    let mut peak = 0.0_f32;
    let mut max_lr_diff = 0.0_f32;
    let mut sum_l = 0.0_f64;
    let mut sum_r = 0.0_f64;
    for &frame in slice {
        if !(frame[0].is_finite() && frame[1].is_finite()) {
            return Err(fault(BufferFault::NotFinite));
        }
        left.push(frame[0]);
        right.push(frame[1]);
        peak = peak.max(frame[0].abs()).max(frame[1].abs());
        max_lr_diff = max_lr_diff.max((frame[0] - frame[1]).abs());
        sum_l += f64::from(frame[0]);
        sum_r += f64::from(frame[1]);
    }
    if peak > 1.0 {
        return Err(fault(BufferFault::OverFullScale { peak }));
    }

    let fade_start = left.len() - fade_frames.min(left.len());
    if let Some(tail) = left.get_mut(fade_start..) {
        fade_in_place(tail, false);
    }
    if let Some(tail) = right.get_mut(fade_start..) {
        fade_in_place(tail, false);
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
/// A buffer whose peak is silence, at or below [`LIN_FLOOR`], is refused.
pub fn normalize_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
    target_dbfs: f32,
) -> Result<Normalized, BufferError> {
    frames_of(BufferEdit::Normalize, left, right)?;
    let fault = |fault| BufferError {
        edit: BufferEdit::Normalize,
        fault,
    };
    if !target_dbfs.is_finite() {
        return Err(fault(BufferFault::TargetNotFinite));
    }
    let target_db = target_dbfs.clamp(MIN_NORMALIZE_TARGET_DBFS, MAX_NORMALIZE_TARGET_DBFS);
    let peak = left
        .iter()
        .chain(right.unwrap_or_default())
        .fold(0.0_f32, |peak, &s| peak.max(sanitize_sample(s).abs()));
    if f64::from(peak) <= LIN_FLOOR {
        return Err(fault(BufferFault::Silent));
    }
    let gain = db_to_lin(target_db) / peak;
    let scaled = |samples: &[f32]| samples.iter().map(|&s| sanitize_sample(s) * gain).collect();
    Ok(Normalized {
        left: scaled(left),
        right: right.map(scaled),
        gain_db: lin_to_db(gain),
    })
}

/// Reverse mono or stereo sample buffers frame-for-frame.
pub fn reverse_sample_buffers(
    left: &[f32],
    right: Option<&[f32]>,
) -> Result<(Vec<f32>, Option<Vec<f32>>), BufferError> {
    frames_of(BufferEdit::Reverse, left, right)?;
    let reversed = |samples: &[f32]| samples.iter().rev().copied().collect();
    Ok((reversed(left), right.map(reversed)))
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
    let total = frames_of(BufferEdit::Fade, left, right)?;
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let fade = fade_frames.clamp(1, end - start);
    let faded = if fade_in {
        start..start + fade
    } else {
        end - fade..end
    };
    let mut new_left = left.to_vec();
    let mut new_right = right.map(<[f32]>::to_vec);
    if let Some(seg) = new_left.get_mut(faded.clone()) {
        fade_in_place(seg, fade_in);
    }
    if let Some(seg) = new_right.as_mut().and_then(|r| r.get_mut(faded)) {
        fade_in_place(seg, fade_in);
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

    #[test]
    fn an_edit_that_makes_nothing_says_which_edit_and_what_was_wrong() {
        use BufferEdit::*;
        use BufferFault::*;
        let error = |edit, fault| Some(BufferError { edit, fault });
        let (three, two) = ([0.5_f32; 3], [0.5_f32; 2]);
        let render = |frames: &[[f32; 2]]| {
            extract_trimmed_voice_buffers(frames, 48_000, 1e-4, -90.0, 2.0, 1e-6).err()
        };

        let cases = [
            (
                trim_sample_buffers(&[], None, 0, 1).err(),
                error(Trim, Empty),
            ),
            (
                reverse_sample_buffers(&three, Some(&two)).err(),
                error(Reverse, ChannelLengths { left: 3, right: 2 }),
            ),
            (
                fade_sample_buffers(&two, Some(&three), 0, 2, 2, true).err(),
                error(Fade, ChannelLengths { left: 2, right: 3 }),
            ),
            (
                normalize_sample_buffers(&three, None, f32::NAN).err(),
                error(Normalize, TargetNotFinite),
            ),
            (
                normalize_sample_buffers(&[0.0; 4], Some(&[f32::NAN; 4]), -0.5).err(),
                error(Normalize, Silent),
            ),
            (render(&[[0.0; 2]; 8]), error(Render, Silent)),
            (
                render(&[[0.5, 0.5], [f32::NAN, 0.0]]),
                error(Render, NotFinite),
            ),
            (
                render(&[[0.5, -1.5], [0.25, 0.0]]),
                error(Render, OverFullScale { peak: 1.5 }),
            ),
        ];
        for (made, expected) in cases {
            assert_eq!(made, expected);
        }
    }

    #[test]
    fn a_buffer_whose_peak_is_at_the_floor_of_level_is_too_silent_to_normalize() {
        let at = |peak: f64| normalize_sample_buffers(&[0.0, peak as f32, 0.0], None, 0.0);
        assert_eq!(
            at(LIN_FLOOR).err().map(|error| error.fault),
            Some(BufferFault::Silent)
        );
        let normalized = at(LIN_FLOOR * 2.0).unwrap();
        assert_eq!(normalized.left[1], 1.0);
    }

    #[test]
    fn a_rendered_voice_is_faded_over_the_tail_it_asks_for_and_no_more() {
        let rate = 48_000;
        // Silence, a steady level for a hundred frames, then a tail below the tail
        // threshold to the end.
        let mut frames = vec![[0.0_f32; 2]; 400];
        for frame in &mut frames[50..150] {
            *frame = [0.5, 0.5];
        }
        for frame in &mut frames[150..] {
            *frame = [1e-6, 1e-6];
        }
        let render = |fade_ms: f64| {
            extract_trimmed_voice_buffers(&frames, rate, 1e-4, -90.0, fade_ms, 1e-6).unwrap()
        };

        // Asked for no fade, the voice is its audible frames, untouched.
        let unfaded = render(0.0);
        assert_eq!(unfaded.left, vec![0.5; 100]);
        assert_eq!(unfaded.right, None);

        // Asked for a millisecond, the tail is kept that long past the last audible
        // frame and faded out over it, from where it is down to silence.
        let fade_frames = 48;
        let faded = render(1.0);
        assert_eq!(faded.left.len(), 100 + fade_frames);
        assert_eq!(faded.left[..100], vec![0.5; 100][..]);
        assert_eq!(faded.left[100], 1e-6);
        assert!(faded.left[100..].windows(2).all(|w| w[1] <= w[0]));
        assert_eq!(faded.left.last(), Some(&0.0));

        // A fade longer than all there is keeps all there is and fades it, however long.
        let whole = render(1e6);
        assert_eq!(whole.left.len(), 350);
        for longer in [1e300, f64::MAX, f64::INFINITY] {
            assert_eq!(render(longer), whole, "{longer}");
        }
        // A fade under nothing, or that is not a number, is none.
        for none in [-5.0, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(render(none), unfaded, "{none}");
        }
    }

    #[test]
    fn a_rendered_tail_fades_from_the_frame_after_the_last_audible_along_a_raised_cosine() {
        // A stereo voice, its right channel half its left.
        let mut frames = vec![[0.0_f32; 2]; 400];
        for frame in &mut frames[50..150] {
            *frame = [0.5, 0.25];
        }
        for frame in &mut frames[150..] {
            *frame = [1e-6, 5e-7];
        }
        let faded = extract_trimmed_voice_buffers(&frames, 48_000, 1e-4, -90.0, 1.0, 1e-6).unwrap();
        let right = faded.right.expect("a stereo voice");
        // Over its 48 frames the fade falls from one to nothing as half of one and the
        // cosine of a half turn times how far along it is.
        let fade = |frame: usize| {
            let along = (frame - 100) as f64 / 47.0;
            (0.5 * (1.0 + (std::f64::consts::PI * along).cos())) as f32
        };
        for frame in 100..148 {
            let (left_heard, right_heard) = (faded.left[frame], right[frame]);
            assert!((left_heard - 1e-6 * fade(frame)).abs() <= 1e-12, "{frame}");
            assert!((right_heard - 5e-7 * fade(frame)).abs() <= 1e-12, "{frame}");
        }
        assert_eq!(faded.left[100], 1e-6);
        assert_eq!((faded.left[147], right[147]), (0.0, 0.0));
    }

    #[test]
    fn a_tail_threshold_over_the_whole_voice_keeps_it_from_its_onset() {
        let mut frames = vec![[0.0_f32; 2]; 400];
        for frame in &mut frames[50..150] {
            *frame = [0.5, 0.5];
        }
        let voice = extract_trimmed_voice_buffers(&frames, 48_000, 1e-4, 6.0, 0.0, 1e-6).unwrap();
        assert_eq!(voice.left, vec![0.5]);
        let voice = extract_trimmed_voice_buffers(&frames, 48_000, 1e-4, 6.0, 1.0, 1e-6).unwrap();
        assert_eq!(voice.left.len(), 49);
        assert_eq!(voice.left[0], 0.5);
    }

    #[test]
    fn an_edit_of_a_buffer_with_no_frames_is_refused_as_empty() {
        let empty = |result: Result<_, BufferError>| result.err().map(|error| error.fault);
        assert_eq!(
            empty(trim_sample_buffers(&[], Some(&[]), 0, 1)),
            Some(BufferFault::Empty)
        );
        assert_eq!(
            empty(fade_sample_buffers(&[], None, 0, 1, 1, false)),
            Some(BufferFault::Empty)
        );
        assert_eq!(
            empty(reverse_sample_buffers(&[], None)),
            Some(BufferFault::Empty)
        );
    }

    #[test]
    fn a_fade_one_frame_long_silences_that_frame_and_nothing_else() {
        let (faded, _) = fade_sample_buffers(&[1.0; 4], None, 1, 4, 1, true).unwrap();
        assert_eq!(faded, vec![1.0, 0.0, 1.0, 1.0]);
        let (faded, _) = fade_sample_buffers(&[1.0; 4], None, 0, 3, 1, false).unwrap();
        assert_eq!(faded, vec![1.0, 1.0, 0.0, 1.0]);
        for fade_in in [true, false] {
            let (faded, _) = fade_sample_buffers(&[1.0], None, 0, 1, 1, fade_in).unwrap();
            assert_eq!(faded, vec![0.0]);
        }
    }
}
