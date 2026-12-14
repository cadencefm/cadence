//! Bars: where each bar of a song starts and what meter it is in.
//!
//! A song in one meter needs no table. One with stretches in other meters is cut into
//! bars exactly, a new bar starting wherever the meter changes.

use crate::time::TimeSignature;

/// A stretch of a song in a meter of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// Its first song step.
    pub from: u64,
    /// The song step after its last.
    pub until: u64,
    pub meter: TimeSignature,
}

/// One bar on the song timeline with its exact step span and active meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarSpan {
    /// Zero-based bar index (`0` = bar 1).
    pub bar: usize,
    /// Inclusive starting song step.
    pub start_step: u64,
    /// Length of this bar in 16th-note steps (`meter.steps_per_bar()` unless truncated by a
    /// mid-bar meter transition).
    pub length_steps: u32,
    /// Active meter of this bar.
    pub meter: TimeSignature,
}

impl BarSpan {
    /// Exclusive ending song step (`start_step + length_steps`).
    #[inline]
    pub fn end_step(self) -> u64 {
        self.start_step + u64::from(self.length_steps)
    }
}

/// Where every bar of a song starts, and its meter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarMap {
    /// The meter of every bar from `tail_start` on.
    default: TimeSignature,
    /// The bars before `tail_start`, written out. None when every bar is in `default`.
    bars: Vec<BarSpan>,
    tail_start: u64,
}

impl BarMap {
    /// The bars of a song in one meter throughout.
    pub const fn uniform(meter: TimeSignature) -> Self {
        Self {
            default: meter,
            bars: Vec::new(),
            tail_start: 0,
        }
    }

    /// The bars of a song in `default` meter but for some stretches, which do not overlap.
    pub fn new(default: TimeSignature, stretches: &[Stretch]) -> Self {
        if stretches.iter().all(|stretch| stretch.meter == default) {
            return Self::uniform(default);
        }
        let meter_at = |step: u64| {
            let inside = stretches
                .iter()
                .find(|stretch| (stretch.from..stretch.until).contains(&step));
            inside.map_or(default, |stretch| stretch.meter)
        };
        let mut boundaries: Vec<u64> = std::iter::once(0)
            .chain(
                stretches
                    .iter()
                    .flat_map(|stretch| [stretch.from, stretch.until]),
            )
            .collect();
        boundaries.sort_unstable();
        boundaries.dedup();
        let last_boundary = boundaries.last().copied().unwrap_or(0);

        let mut bars = Vec::new();
        let mut step = 0u64;
        while step < last_boundary {
            let meter = meter_at(step);
            let full_end = step.saturating_add(meter.steps_per_bar() as u64);
            let first_after = boundaries.partition_point(|&boundary| boundary <= step);
            let end = boundaries[first_after..]
                .iter()
                .take_while(|&&boundary| boundary < full_end)
                .find(|&&boundary| meter_at(boundary) != meter)
                .copied()
                .unwrap_or(full_end);
            let length_steps = end.saturating_sub(step).max(1) as u32;
            bars.push(BarSpan {
                bar: bars.len(),
                start_step: step,
                length_steps,
                meter,
            });
            step += u64::from(length_steps);
        }
        Self {
            default,
            bars,
            tail_start: step,
        }
    }

    /// Whether every bar is in the same meter.
    pub fn is_uniform(&self) -> bool {
        self.bars.is_empty()
    }

    /// The bar so many bars after the tail starts.
    fn tail_bar(&self, past: u64) -> BarSpan {
        let steps = self.default.steps_per_bar() as u64;
        BarSpan {
            bar: self.bars.len() + past as usize,
            start_step: self.tail_start + past * steps,
            length_steps: steps as u32,
            meter: self.default,
        }
    }

    /// A bar, counting from 0.
    pub fn bar_span(&self, bar: usize) -> BarSpan {
        let written = self.bars.get(bar).copied();
        written.unwrap_or_else(|| self.tail_bar((bar - self.bars.len()) as u64))
    }

    /// The bar a song step is in.
    pub fn bar_at_step(&self, step: u64) -> BarSpan {
        if step < self.tail_start {
            let after = self.bars.partition_point(|bar| bar.start_step <= step);
            return self.bars[after.saturating_sub(1)];
        }
        let steps = self.default.steps_per_bar() as u64;
        self.tail_bar((step - self.tail_start) / steps)
    }

    /// Inclusive start step of 0-based `bar` (equivalently, the exclusive end step of the first
    /// `bar` bars).
    #[inline]
    pub fn bar_start(&self, bar: usize) -> u64 {
        self.bar_span(bar).start_step
    }

    /// Exclusive end step of 0-based `bar`.
    #[inline]
    pub fn bar_end(&self, bar: usize) -> u64 {
        self.bar_span(bar).end_step()
    }

    /// Minimum number of bars whose combined steps cover `[0, end_step)`.
    pub fn bars_covering(&self, end_step: u64) -> usize {
        if end_step == 0 {
            return 0;
        }
        self.bar_at_step(end_step - 1).bar + 1
    }

    /// One-based `(bar, beat, step_in_beat)` position of `step`.
    pub fn step_to_bar_beat_step(&self, step: u64) -> (usize, usize, usize) {
        let span = self.bar_at_step(step);
        let rel = (step - span.start_step) as usize;
        let sp_beat = span.meter.steps_per_beat();
        (span.bar + 1, rel / sp_beat + 1, rel % sp_beat + 1)
    }

    /// Canonical `BBB.B.S` transport readout (e.g. `001.1.1`, `009.7.2`).
    pub fn format_pos(&self, step: u64) -> String {
        let (bar, beat, sub) = self.step_to_bar_beat_step(step);
        format!("{bar:03}.{beat}.{sub}")
    }

    /// Floor `step` to the start of its containing bar.
    #[inline]
    pub fn snap_bar_down(&self, step: u64) -> u64 {
        self.bar_at_step(step).start_step
    }

    /// Ceil `step` to the next bar start (returning `step` unchanged if already on a bar start).
    #[inline]
    pub fn snap_bar_up(&self, step: u64) -> u64 {
        let span = self.bar_at_step(step);
        if step == span.start_step {
            step
        } else {
            span.end_step()
        }
    }

    /// Previous bar downbeat before `step` (if mid-bar, jumps to this bar's downbeat; if on a
    /// downbeat, jumps to the prior bar's downbeat).
    pub fn prev_bar_start(&self, step: u64) -> u64 {
        let span = self.bar_at_step(step);
        if step > span.start_step {
            span.start_step
        } else {
            self.bar_start(span.bar.saturating_sub(1))
        }
    }

    /// Next bar downbeat strictly after `step`.
    #[inline]
    pub fn next_bar_start(&self, step: u64) -> u64 {
        self.bar_at_step(step).end_step()
    }

    /// `(previous, upcoming)` beat boundaries around `next`, where `upcoming >= next` and
    /// `previous < next` (or `0` at step `0`). Used by live launch quantization.
    pub fn prev_and_next_beat(&self, next: u64) -> (u64, u64) {
        let span = self.bar_at_step(next);
        let sp_beat = span.meter.steps_per_beat() as u64;
        let rel = next - span.start_step;
        let upcoming = if rel.is_multiple_of(sp_beat) {
            next
        } else {
            let next_beat = span.start_step + rel.div_ceil(sp_beat) * sp_beat;
            next_beat.min(span.end_step())
        };
        let previous = if next == 0 {
            0
        } else if rel > 0 {
            let prev_rel = (rel - 1) / sp_beat * sp_beat;
            span.start_step + prev_rel
        } else {
            // `next == span.start_step` (> 0): last beat inside the preceding bar.
            let prev_bar = self.bar_span(span.bar - 1);
            let prev_sp_beat = prev_bar.meter.steps_per_beat() as u64;
            let last_rel =
                (u64::from(prev_bar.length_steps).saturating_sub(1)) / prev_sp_beat * prev_sp_beat;
            prev_bar.start_step + last_rel
        };
        (previous, upcoming)
    }

    /// `(previous, upcoming)` `bar_count`-bar boundaries around `next`, where `upcoming >= next`
    /// and `previous < next` (or `0` at step `0`).
    pub fn prev_and_next_bar_group(&self, next: u64, bar_count: u32) -> (u64, u64) {
        let c = (bar_count.max(1)) as usize;
        let span = self.bar_at_step(next);
        if next == span.start_step && span.bar.is_multiple_of(c) {
            let previous = if span.bar >= c {
                self.bar_start(span.bar - c)
            } else {
                0
            };
            (previous, next)
        } else {
            let prev_group_bar = (span.bar / c) * c;
            let previous = self.bar_start(prev_group_bar);
            let upcoming = self.bar_start(prev_group_bar + c);
            (previous, upcoming)
        }
    }

    /// All [`BarSpan`]s intersecting `[start_step, end_step)`.
    pub fn spans_in_step_range(&self, start_step: u64, end_step: u64) -> Vec<BarSpan> {
        if end_step <= start_step {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut span = self.bar_at_step(start_step);
        while span.start_step < end_step {
            out.push(span);
            span = self.bar_span(span.bar + 1);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_meter(from: u64, until: u64, numerator: u8, denominator: u8) -> Stretch {
        Stretch {
            from,
            until,
            meter: TimeSignature::new(numerator, denominator).unwrap(),
        }
    }

    #[test]
    fn a_song_in_one_meter_needs_no_table() {
        let map = BarMap::new(TimeSignature::COMMON, &[in_meter(64, 128, 4, 4)]);
        assert!(map.is_uniform());
        assert_eq!(map, BarMap::uniform(TimeSignature::COMMON));
        assert_eq!(map.bar_start(16), 256);
    }

    #[test]
    fn bars_follow_the_meter_of_each_stretch() {
        // Four bars of 4/4, four of 7/8 (steps 64..120), four of 6/8 (120..168), then 4/4.
        let stretches = [in_meter(64, 120, 7, 8), in_meter(120, 168, 6, 8)];
        let map = BarMap::new(TimeSignature::COMMON, &stretches);
        assert!(!map.is_uniform());
        assert_eq!(map.bar_start(0), 0);
        assert_eq!(map.bar_start(4), 64);
        assert_eq!(map.bar_span(4).length_steps, 14);
        assert_eq!(map.bar_span(4).meter, TimeSignature::new(7, 8).unwrap());
        assert_eq!(map.bar_start(8), 120);
        assert_eq!(map.bar_span(8).length_steps, 12);
        assert_eq!(map.bar_span(8).meter, TimeSignature::new(6, 8).unwrap());
        assert_eq!(map.bar_start(12), 168);
        assert_eq!(map.bar_span(12).length_steps, 16);
        assert_eq!(map.bar_start(16), 232);

        assert_eq!(map.format_pos(0), "001.1.1");
        assert_eq!(map.format_pos(64), "005.1.1");
        assert_eq!(map.format_pos(77), "005.7.2");
        assert_eq!(map.format_pos(120), "009.1.1");
        assert_eq!(map.format_pos(126), "009.2.1");
        assert_eq!(map.format_pos(131), "009.2.6");
        assert_eq!(map.format_pos(168), "013.1.1");

        assert_eq!(map.prev_and_next_bar_group(79, 1), (78, 92));
        assert_eq!(map.prev_and_next_beat(127), (126, 132));
        assert_eq!(map.bars_covering(232), 16);
        assert_eq!(map.bars_covering(233), 17);
    }

    #[test]
    fn a_meter_that_changes_inside_a_bar_cuts_the_bar_short() {
        let map = BarMap::new(TimeSignature::COMMON, &[in_meter(8, 22, 7, 8)]);
        let spans: Vec<_> = (0..3).map(|bar| map.bar_span(bar)).collect();
        let laid: Vec<_> = spans
            .iter()
            .map(|span| (span.start_step, span.length_steps))
            .collect();
        assert_eq!(laid, [(0, 8), (8, 14), (22, 16)]);
    }
}
