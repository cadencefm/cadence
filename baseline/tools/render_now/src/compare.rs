//! How a render compares with the released editor's render of the same project.
//!
//! Two renders that sound alike need not match sample for sample: whatever runs
//! free of the notes starts where its seed puts it. So the comparison says three
//! things: how far apart in time the two are, how much of the reference is left
//! when one is taken from the other, and how the loudness of one follows the
//! loudness of the other over short windows, which does not depend on phase.

use cadence_audio_codec::{decode, MAX_SAMPLE_FILE_BYTES};
use std::io::Read;
use std::path::Path;

/// A render as one channel: the two sides averaged.
pub struct Mono {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Mono {
    pub fn of(left: &[f32], right: &[f32], rate: u32) -> Self {
        let both = left.iter().zip(right);
        Self {
            samples: both.map(|(left, right)| 0.5 * (left + right)).collect(),
            rate,
        }
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|why| why.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_SAMPLE_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|why| why.to_string())?;
        if bytes.len() as u64 > MAX_SAMPLE_FILE_BYTES {
            return Err(format!(
                "{} is more than {MAX_SAMPLE_FILE_BYTES} bytes",
                path.display()
            ));
        }
        let sample = decode(bytes, Some("wav")).map_err(|why| format!("{why:?}"))?;
        let audio = sample.audio();
        let left = audio.left();
        Ok(Self::of(
            left,
            audio.right().unwrap_or(left),
            audio.sample_rate(),
        ))
    }
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.max(1e-9).log10()
}

fn rms(samples: &[f32]) -> f64 {
    let squares: f64 = samples
        .iter()
        .map(|&sample| f64::from(sample).powi(2))
        .sum();
    (squares / samples.len().max(1) as f64).sqrt()
}

/// How loud each window of so many frames is.
fn contour(samples: &[f32], window: usize) -> Vec<f64> {
    samples.chunks(window).map(rms).collect()
}

/// How many frames later `now` is than `reference`, found where their loudness over
/// the first stretch that has sound lines up best: first by windows of eight frames,
/// then by the frame.
fn lag(reference: &[f32], now: &[f32]) -> isize {
    const COARSE: usize = 8;
    const REACH: isize = 256;
    let start = reference.iter().position(|sample| sample.abs() > 1e-3);
    let start = start.unwrap_or(0).saturating_sub(4_096);
    let stretch = |samples: &[f32], frames: usize| -> Vec<f32> {
        let end = (start + frames).min(samples.len());
        samples.get(start..end).unwrap_or(&[]).to_vec()
    };
    let best = |a: &[f64], b: &[f64], reach: isize| -> isize {
        let score = |lag: isize| -> f64 {
            let pairs = a.iter().enumerate().filter_map(|(at, a)| {
                let other = usize::try_from(at as isize + lag).ok()?;
                Some(a * b.get(other)?)
            });
            pairs.sum()
        };
        let lags = -reach..=reach;
        lags.max_by(|x, y| score(*x).total_cmp(&score(*y)))
            .unwrap_or(0)
    };
    let frames = 4 * 48_000;
    let (a, b) = (stretch(reference, frames), stretch(now, frames));
    let coarse = best(&contour(&a, COARSE), &contour(&b, COARSE), REACH) * COARSE as isize;
    // By the frame, on the waveforms themselves, around where the windows agreed.
    let fine = |lag: isize| -> f64 {
        let pairs = a.iter().take(48_000).enumerate().filter_map(|(at, a)| {
            let other = usize::try_from(at as isize + lag).ok()?;
            Some(f64::from(*a) * f64::from(*b.get(other)?))
        });
        pairs.sum()
    };
    let near = coarse - 2 * COARSE as isize..=coarse + 2 * COARSE as isize;
    near.max_by(|x, y| fine(*x).total_cmp(&fine(*y)))
        .unwrap_or(coarse)
}

/// What comparing a render with its reference came to, as a line. With `profile`,
/// lines follow that say, second by second, how loud the reference is and how much
/// is left over there.
pub fn compare(reference: &Mono, now: &Mono, profile: bool) -> String {
    if reference.rate != now.rate {
        return format!("rates differ: {} against {}", reference.rate, now.rate);
    }
    let lag = lag(&reference.samples, &now.samples);
    let (ahead, behind) = (lag.max(0) as usize, (-lag).max(0) as usize);
    let now_from = now.samples.get(ahead..).unwrap_or(&[]);
    let reference_from = reference.samples.get(behind..).unwrap_or(&[]);
    // Each fades out over its last frames, and they are not the same frames.
    let faded = reference.rate as usize / 100;
    let frames = now_from.len().min(reference_from.len());
    let frames = frames.saturating_sub(faded);
    let (a, b) = (&reference_from[..frames], &now_from[..frames]);

    let left_over: Vec<f32> = a.iter().zip(b).map(|(a, b)| b - a).collect();
    let residual = db(rms(&left_over) / rms(a).max(1e-9));

    // Loudness over windows of fifty milliseconds, where either has sound.
    let window = reference.rate as usize / 20;
    let (in_a, in_b) = (contour(a, window), contour(b, window));
    let floor = 1e-3;
    let windows = in_a.iter().zip(&in_b).enumerate();
    let sounding = windows.filter(|(_, (a, b))| **a > floor || **b > floor);
    let apart = sounding.map(|(at, (a, b))| (at, db(b.max(1e-5) / a.max(1e-5))));
    let apart: Vec<(usize, f64)> = apart.collect();
    let mean = apart.iter().map(|(_, apart)| apart).sum::<f64>() / apart.len().max(1) as f64;
    let furthest = apart.iter().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
    let furthest_at = furthest.map_or(0.0, |(at, _)| *at as f64 * 0.05);
    let mut apart: Vec<f64> = apart.iter().map(|(_, apart)| apart.abs()).collect();
    apart.sort_by(f64::total_cmp);
    let at = |part: f64| -> f64 {
        let index = (apart.len().saturating_sub(1) as f64 * part).round() as usize;
        apart.get(index).copied().unwrap_or(0.0)
    };
    let over = apart.iter().filter(|apart| **apart > 3.0).count();
    let mut said = format!(
        "frames {} against {}\tlag {lag}\tlevel {:+.2} dB\tleft over {residual:.1} dB\t\
         loudness apart: {mean:+.2} dB mean, {:.2} median, {:.2} at 95%, {:.1} most \
         at {furthest_at:.2} s, {over} of {} windows past 3 dB",
        now.samples.len(),
        reference.samples.len(),
        db(rms(b) / rms(a).max(1e-9)),
        at(0.5),
        at(0.95),
        at(1.0),
        apart.len(),
    );
    if profile {
        let second = reference.rate as usize;
        let seconds = a.chunks(second).zip(left_over.chunks(second)).enumerate();
        for (at, (reference, left_over)) in seconds {
            let (level, left) = (rms(reference), rms(left_over));
            let line = format!(
                "\n  {at:4} s\t{:6.1} dBFS\tleft over {:6.1} dB",
                db(level),
                db(left / level.max(1e-9))
            );
            said.push_str(&line);
        }
    }
    said
}
