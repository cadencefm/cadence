//! Where a sample is cut: slice markers found at its transients or on an even grid, each
//! moved to the nearest zero crossing so a slice starts without a click.

use crate::finite::sanitize_clamp;
use crate::peaks::mono_at;

/// The most slice markers one sample carries.
pub const MAX_SAMPLE_SLICES: usize = 64;

/// Snap `frame` to the nearest zero-crossing within `±search_radius` frames inside
/// `[min_frame, max_frame]`, minimizing click artifacts at crop/loop/slice boundaries.
pub fn snap_to_zero_crossing(
    left: &[f32],
    right: Option<&[f32]>,
    frame: usize,
    min_frame: usize,
    max_frame: usize,
    search_radius: usize,
) -> usize {
    let total = left.len();
    if total < 2 {
        return frame.min(total);
    }
    let lo_bound = min_frame.min(total - 1);
    let hi_bound = max_frame.min(total - 1).max(lo_bound);
    let target = frame.clamp(lo_bound, hi_bound);
    if search_radius == 0 || hi_bound <= lo_bound {
        return target;
    }
    let search_lo = target.saturating_sub(search_radius).max(lo_bound);
    let search_hi = target.saturating_add(search_radius).min(hi_bound);

    let mut best: Option<(usize, usize, f32)> = None; // (dist, idx, abs_val)
    let mut prev = mono_at(left, right, search_lo);
    for idx in (search_lo + 1)..=search_hi {
        let cur = mono_at(left, right, idx);
        let crossed = (prev <= 0.0 && cur >= 0.0) || (prev >= 0.0 && cur <= 0.0);
        if crossed {
            let candidate = if prev.abs() <= cur.abs() {
                idx - 1
            } else {
                idx
            };
            let val = mono_at(left, right, candidate).abs();
            let dist = candidate.abs_diff(target);
            let better = match best {
                None => true,
                Some((best_dist, _, best_val)) => {
                    dist < best_dist || (dist == best_dist && val < best_val)
                }
            };
            if better {
                best = Some((dist, candidate, val));
            }
        }
        prev = cur;
    }
    best.map_or(target, |(_, idx, _)| idx)
}

/// Default zero-crossing search radius (~4 ms, capped to `256` frames).
#[inline]
pub fn default_zero_snap_radius(sample_rate: u32) -> usize {
    ((sample_rate.max(8_000) as usize) / 250).clamp(32, 256)
}

/// Refractory interval limits for transient detection, shared with the slicing controls.
pub const MIN_TRANSIENT_GAP_MS: f32 = 15.0;
pub const MAX_TRANSIENT_GAP_MS: f32 = 500.0;

/// Detect musical onset/transient slice markers inside `[start_frame, end_frame)`.
///
/// Uses a dual-band (high-pass + broadband) log-energy flux novelty curve with an adaptive
/// moving threshold, `min_gap_ms` refractory debouncing, attack-foot backtracking, and
/// zero-crossing snapping.
///
/// - `sensitivity`: `0.0..=1.0` (`0.0` = strictest / loudest peaks only, `1.0` = most sensitive).
/// - `min_gap_ms`: minimum spacing between consecutive slices in milliseconds (`15.0..=500.0`).
/// - `max_slices`: hard cap on returned slice count (clamped to `1..=MAX_SAMPLE_SLICES`).
#[allow(clippy::too_many_arguments)]
pub fn detect_transient_slices(
    left: &[f32],
    right: Option<&[f32]>,
    sample_rate: u32,
    start_frame: usize,
    end_frame: usize,
    sensitivity: f32,
    min_gap_ms: f32,
    max_slices: usize,
) -> Vec<usize> {
    let total = left.len();
    if total == 0 || max_slices == 0 {
        return Vec::new();
    }
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let span = end - start;
    let sr = sample_rate.clamp(8_000, 384_000) as f32;
    let sens = sanitize_clamp(sensitivity, 0.0, 1.0, 0.5);
    let min_gap_ms = sanitize_clamp(min_gap_ms, MIN_TRANSIENT_GAP_MS, MAX_TRANSIENT_GAP_MS, 50.0);
    let min_gap_frames = ((min_gap_ms * 0.001) * sr).round() as usize;
    let cap = max_slices.min(MAX_SAMPLE_SLICES);

    // Analysis hop (~2.5 ms) and window (2 * hop).
    let hop = ((sr / 400.0).round() as usize).clamp(32, 256);
    if span < hop * 2 {
        return vec![start];
    }
    let win = hop * 2;
    let num_hops = (span.saturating_sub(win)) / hop + 1;
    if num_hops < 3 {
        return vec![start];
    }

    // Compute broadband & first-difference (HF-emphasized) RMS energy per analysis hop.
    let mut bb_log = Vec::with_capacity(num_hops);
    let mut hf_log = Vec::with_capacity(num_hops);
    let mut hop_peak = Vec::with_capacity(num_hops);
    let mut global_peak = 0.0_f32;
    const LOG_COMP: f32 = 40.0;

    for h in 0..num_hops {
        let base = start + h * hop;
        let stop = (base + win).min(end);
        let mut bb_sum = 0.0_f32;
        let mut hf_sum = 0.0_f32;
        let mut peak = 0.0_f32;
        let mut prev = mono_at(left, right, base);
        for i in base..stop {
            let x = mono_at(left, right, i);
            let ax = x.abs();
            if ax > peak {
                peak = ax;
            }
            bb_sum += x * x;
            let diff = x - prev;
            hf_sum += diff * diff;
            prev = x;
        }
        let n = (stop - base).max(1) as f32;
        let bb_rms = (bb_sum / n).sqrt();
        let hf_rms = (hf_sum / n).sqrt();
        bb_log.push((1.0 + LOG_COMP * bb_rms).ln());
        hf_log.push((1.0 + LOG_COMP * hf_rms).ln());
        hop_peak.push(peak);
        if peak > global_peak {
            global_peak = peak;
        }
    }

    if global_peak < 1e-4 {
        return vec![start];
    }

    // Half-wave rectified combined log-energy flux novelty curve.
    let mut flux = Vec::with_capacity(num_hops);
    flux.push(0.0_f32);
    for (hf, bb) in hf_log.windows(2).zip(bb_log.windows(2)) {
        let (&[hf_prev, hf_cur], &[bb_prev, bb_cur]) = (hf, bb) else {
            continue;
        };
        let df_hf = (hf_cur - hf_prev).max(0.0);
        let df_bb = (bb_cur - bb_prev).max(0.0);
        flux.push(df_hf * 0.70 + df_bb * 0.55);
    }
    // Check if audio starts abruptly right at `start` (hop 0 already loud).
    let noise_floor = (global_peak * (0.08 - sens * 0.065)).max(0.004);
    let start_is_attack = hop_peak.first().copied().unwrap_or(0.0) >= noise_floor * 1.5;

    // Adaptive local threshold over ±75 ms neighborhood.
    let half_ctx = ((0.075 * sr) / hop as f32).round().max(3.0) as usize;
    let thresh_mult = 2.6 - sens * 1.65; // sens=0.0 -> 2.6x, sens=0.55 -> 1.69x, sens=1.0 -> 0.95x
    let min_flux = (0.36 - sens * 0.30).max(0.035);
    let min_gap_hops = (min_gap_frames / hop).max(1);
    let snap_radius = default_zero_snap_radius(sample_rate);

    let mut raw_peaks: Vec<(usize, f32)> = Vec::new();
    let mut last_picked_hop: Option<usize> = None;

    if start_is_attack {
        raw_peaks.push((0, flux.get(1).copied().unwrap_or(1.0).max(1.0)));
        last_picked_hop = Some(0);
    }

    for (offset, win) in flux.windows(3).enumerate() {
        let h = offset + 1;
        let &[prev_f, f, next_f] = win else {
            continue;
        };
        if f < min_flux {
            continue;
        }
        // Strict local maximum (allowing flat plateau start).
        if f < prev_f || f <= next_f {
            continue;
        }
        // Verify real audible energy at or immediately after this onset.
        let peak_here = hop_peak.get(h).copied().unwrap_or(0.0);
        let peak_next = hop_peak.get(h + 1).copied().unwrap_or(peak_here);
        let local_peak = peak_here.max(peak_next);
        if local_peak < noise_floor {
            continue;
        }
        // Local adaptive mean threshold.
        let ctx_lo = h.saturating_sub(half_ctx);
        let ctx_hi = (h + half_ctx + 1).min(num_hops);
        let ctx_slice = flux.get(ctx_lo..ctx_hi).unwrap_or(&[]);
        let ctx_mean = ctx_slice.iter().sum::<f32>() / ctx_slice.len().max(1) as f32;
        if f < ctx_mean * thresh_mult + min_flux * 0.45 {
            continue;
        }
        if let Some(prev_h) = last_picked_hop {
            if h.saturating_sub(prev_h) < min_gap_hops {
                // Keep the stronger onset if two triggers collide within min_gap.
                if let Some(last) = raw_peaks.last_mut() {
                    if prev_h > 0 && f > last.1 * 1.25 {
                        *last = (h, f);
                        last_picked_hop = Some(h);
                    }
                }
                continue;
            }
        }
        raw_peaks.push((h, f));
        last_picked_hop = Some(h);
    }

    // Backtrack each peak to its attack foot and refine to exact sample + zero-crossing.
    let mut candidates: Vec<(usize, f32)> = Vec::with_capacity(raw_peaks.len());
    for (h, strength) in raw_peaks {
        if h == 0 {
            candidates.push((start, strength));
            continue;
        }
        let mut foot = h;
        let peak_here = hop_peak.get(h).copied().unwrap_or(0.0);
        let peak_next = hop_peak.get(h + 1).copied().unwrap_or(peak_here);
        let peak_amp = peak_here.max(peak_next);
        let foot_thresh = (peak_amp * 0.12).max(noise_floor * 0.5);
        while foot > 0
            && foot + 3 >= h
            && hop_peak.get(foot - 1).copied().unwrap_or(0.0) >= foot_thresh
        {
            let prev_flux = flux.get(foot - 1).copied().unwrap_or(0.0);
            let cur_flux = flux.get(foot).copied().unwrap_or(0.0);
            if prev_flux <= cur_flux * 0.15 {
                break;
            }
            foot -= 1;
        }
        let approx = (start + foot * hop).min(end.saturating_sub(1));
        let snapped = snap_to_zero_crossing(
            left,
            right,
            approx,
            start,
            end.saturating_sub(1),
            snap_radius.min(hop),
        );
        candidates.push((snapped, strength));
    }

    // If more onsets than `cap`, keep the strongest `cap` peaks (preserving chronological order).
    if candidates.len() > cap {
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
        candidates.truncate(cap);
    }
    candidates.sort_by_key(|c| c.0);
    let mut frames: Vec<usize> = Vec::with_capacity(candidates.len());
    for (frame, _) in candidates {
        if frames.last().is_none_or(|&prev| frame > prev) {
            frames.push(frame);
        }
    }
    if frames.is_empty() {
        frames.push(start);
    }
    frames
}

/// Divide `[start_frame, end_frame)` into `divisions` (`2..=MAX_SAMPLE_SLICES`) equal grid slices,
/// optionally snapping interior slice points to the nearest zero-crossing.
pub fn detect_grid_slices(
    start_frame: usize,
    end_frame: usize,
    divisions: usize,
    left: &[f32],
    right: Option<&[f32]>,
    sample_rate: u32,
    snap_zero: bool,
) -> Vec<usize> {
    let total = left.len();
    if total == 0 {
        return Vec::new();
    }
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let span = end - start;
    let count = divisions.clamp(1, MAX_SAMPLE_SLICES).min(span);
    if count <= 1 {
        return vec![start];
    }
    let radius = default_zero_snap_radius(sample_rate).min(span / (count * 4).max(1));
    let mut out = Vec::with_capacity(count);
    out.push(start);
    for i in 1..count {
        let raw = start + i * span / count;
        let frame = if snap_zero && radius > 0 {
            snap_to_zero_crossing(left, right, raw, start + 1, end.saturating_sub(1), radius)
        } else {
            raw
        };
        if out.last().is_none_or(|&prev| frame > prev && frame < end) {
            out.push(frame);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_drum_loop(sr: u32, hit_frames: &[usize], total_frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0_f32; total_frames];
        for &hit in hit_frames {
            let len = (sr as usize / 10).min(total_frames.saturating_sub(hit));
            for i in 0..len {
                let t = i as f32 / sr as f32;
                let env = (-t * 45.0).exp();
                let click = (2.0 * std::f32::consts::PI * 1_600.0 * t).sin() * (-t * 220.0).exp();
                let body = (2.0 * std::f32::consts::PI * 110.0 * t).sin() * env;
                buf[hit + i] += (click * 0.7 + body * 0.6).clamp(-1.0, 1.0);
            }
        }
        buf
    }

    #[test]
    fn transient_detector_finds_four_percussive_hits_with_zero_crossing_snap() {
        let sr = 48_000;
        let hits = [4_800, 16_800, 28_800, 40_800];
        let audio = synthetic_drum_loop(sr, &hits, 48_000);

        let detected = detect_transient_slices(&audio, None, sr, 0, audio.len(), 0.55, 50.0, 32);
        assert_eq!(
            detected.len(),
            4,
            "expected 4 detected onsets, got {detected:?}"
        );
        for (&expected, &actual) in hits.iter().zip(&detected) {
            assert!(
                actual.abs_diff(expected) <= 400,
                "onset {actual} drifted too far from true hit {expected}"
            );
        }
    }

    #[test]
    fn mono_nan_and_non_finite_transient_params_sanitize_cleanly() {
        let mut mono = vec![0.0_f32; 4_800];
        mono[1_000] = f32::NAN;
        mono[1_001] = f32::INFINITY;
        mono[2_400] = 0.9;
        mono[2_401] = -0.8;

        let slices =
            detect_transient_slices(&mono, None, 48_000, 0, mono.len(), f32::NAN, f32::NAN, 8);
        assert!(!slices.is_empty());
        assert!(slices.iter().all(|&f| f < mono.len()));
    }
}
