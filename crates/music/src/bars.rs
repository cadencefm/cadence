//! Bars: where each bar of a song starts and what meter it is in.
//!
//! A song in one meter needs no table. One with stretches in other meters is cut into
//! runs of bars, one run for each stretch of one meter, a new bar starting wherever the
//! meter changes. The table holds a run, not a bar, so it is as long as the list of
//! stretches however many bars they hold, and every position is found by arithmetic
//! that stops at the ends of what a number holds.

use crate::time::TimeSignature;
use std::fmt;

/// A stretch of a song in a meter of its own. One that ends where it starts, or
/// before, holds no steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// Its first song step.
    pub from: u64,
    /// The song step after its last.
    pub until: u64,
    pub meter: TimeSignature,
}

/// Stretches that share a step, so no one meter holds there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlapping {
    /// The first step two stretches share.
    pub at: u64,
}

impl fmt::Display for Overlapping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "two stretches in meters of their own share step {}",
            self.at
        )
    }
}

impl std::error::Error for Overlapping {}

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
    /// Exclusive ending song step (`start_step + length_steps`), or the last step a
    /// number holds.
    #[inline]
    pub fn end_step(self) -> u64 {
        self.start_step.saturating_add(u64::from(self.length_steps))
    }
}

/// Bars in one meter from one step to another, the last cut short where the next run
/// starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    /// Its first bar.
    bar: usize,
    /// Its first step.
    start: u64,
    /// The step after its last.
    end: u64,
    meter: TimeSignature,
}

impl Run {
    fn steps_per_bar(self) -> u64 {
        self.meter.steps_per_bar() as u64
    }

    /// How many bars it holds.
    fn bars(self) -> usize {
        let bars = (self.end - self.start).div_ceil(self.steps_per_bar());
        usize::try_from(bars).unwrap_or(usize::MAX)
    }

    /// Its bar so many bars in.
    fn bar(self, within: u64) -> BarSpan {
        let start_step = self.start + within * self.steps_per_bar();
        BarSpan {
            bar: self.bar + within as usize,
            start_step,
            length_steps: (self.end - start_step).min(self.steps_per_bar()) as u32,
            meter: self.meter,
        }
    }
}

/// Where every bar of a song starts, and its meter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarMap {
    /// The meter of every bar from the tail on.
    default: TimeSignature,
    /// The runs before the tail, in order. None when every bar is in `default`.
    runs: Vec<Run>,
    /// The first bar of the tail.
    tail_bar: usize,
    /// The first step of the tail.
    tail_start: u64,
}

impl BarMap {
    /// The bars of a song in one meter throughout.
    pub const fn uniform(meter: TimeSignature) -> Self {
        Self {
            default: meter,
            runs: Vec::new(),
            tail_bar: 0,
            tail_start: 0,
        }
    }

    /// The bars of a song in `default` meter but for some stretches, in any order. Refused
    /// when two stretches share a step.
    pub fn new(default: TimeSignature, stretches: &[Stretch]) -> Result<Self, Overlapping> {
        let mut stretches: Vec<_> = stretches
            .iter()
            .copied()
            .filter(|stretch| stretch.from < stretch.until)
            .collect();
        stretches.sort_unstable_by_key(|stretch| stretch.from);
        if let Some(pair) = stretches
            .windows(2)
            .find(|pair| pair[1].from < pair[0].until)
        {
            return Err(Overlapping { at: pair[1].from });
        }

        // The song from its start in stretches of one meter, `default` between them.
        let mut laid: Vec<(u64, u64, TimeSignature)> = Vec::new();
        let mut lay = |start: u64, end: u64, meter: TimeSignature| match laid.last_mut() {
            _ if start == end => {}
            Some(last) if last.2 == meter => last.1 = end,
            _ => laid.push((start, end, meter)),
        };
        let mut at = 0;
        for stretch in &stretches {
            lay(at, stretch.from, default);
            lay(stretch.from, stretch.until, stretch.meter);
            at = stretch.until;
        }
        if laid.last().is_some_and(|last| last.2 == default) {
            laid.pop();
        }

        let mut runs = Vec::with_capacity(laid.len());
        let mut bar = 0usize;
        for (start, end, meter) in laid {
            let run = Run {
                bar,
                start,
                end,
                meter,
            };
            bar = bar.saturating_add(run.bars());
            runs.push(run);
        }
        Ok(Self {
            default,
            tail_start: runs.last().map_or(0, |run| run.end),
            tail_bar: bar,
            runs,
        })
    }

    /// Whether every bar is in the same meter.
    pub fn is_uniform(&self) -> bool {
        self.runs.is_empty()
    }

    /// The bar so many bars after the tail starts.
    fn tail(&self, past: u64) -> BarSpan {
        let steps = self.default.steps_per_bar() as u64;
        let past_bars = usize::try_from(past).unwrap_or(usize::MAX);
        BarSpan {
            bar: self.tail_bar.saturating_add(past_bars),
            start_step: self.tail_start.saturating_add(past.saturating_mul(steps)),
            length_steps: steps as u32,
            meter: self.default,
        }
    }

    /// A bar, counting from 0.
    pub fn bar_span(&self, bar: usize) -> BarSpan {
        if bar >= self.tail_bar {
            return self.tail((bar - self.tail_bar) as u64);
        }
        let run = self.runs[self.runs.partition_point(|run| run.bar <= bar) - 1];
        run.bar((bar - run.bar) as u64)
    }

    /// The bar a song step is in.
    pub fn bar_at_step(&self, step: u64) -> BarSpan {
        if step < self.tail_start {
            let run = self.runs[self.runs.partition_point(|run| run.start <= step) - 1];
            return run.bar((step - run.start) / run.steps_per_bar());
        }
        let steps = self.default.steps_per_bar() as u64;
        self.tail((step - self.tail_start) / steps)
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
        self.bar_at_step(end_step - 1).bar.saturating_add(1)
    }

    /// One-based `(bar, beat, step_in_beat)` position of `step`.
    pub fn step_to_bar_beat_step(&self, step: u64) -> (usize, usize, usize) {
        let span = self.bar_at_step(step);
        let rel = (step - span.start_step) as usize;
        let sp_beat = span.meter.steps_per_beat();
        (
            span.bar.saturating_add(1),
            rel / sp_beat + 1,
            rel % sp_beat + 1,
        )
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
            let next_beat = span
                .start_step
                .saturating_add(rel.div_ceil(sp_beat) * sp_beat);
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
            let upcoming = self.bar_start(prev_group_bar.saturating_add(c));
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
            let next = self.bar_span(span.bar.saturating_add(1));
            if next.start_step <= span.start_step {
                break;
            }
            span = next;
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
        let map = BarMap::new(TimeSignature::COMMON, &[in_meter(64, 128, 4, 4)]).unwrap();
        assert!(map.is_uniform());
        assert_eq!(map, BarMap::uniform(TimeSignature::COMMON));
        assert_eq!(map.bar_start(16), 256);
    }

    #[test]
    fn bars_follow_the_meter_of_each_stretch() {
        // Four bars of 4/4, four of 7/8 (steps 64..120), four of 6/8 (120..168), then 4/4.
        let stretches = [in_meter(64, 120, 7, 8), in_meter(120, 168, 6, 8)];
        let map = BarMap::new(TimeSignature::COMMON, &stretches).unwrap();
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
        let map = BarMap::new(TimeSignature::COMMON, &[in_meter(8, 22, 7, 8)]).unwrap();
        let spans: Vec<_> = (0..3).map(|bar| map.bar_span(bar)).collect();
        let laid: Vec<_> = spans
            .iter()
            .map(|span| (span.start_step, span.length_steps))
            .collect();
        assert_eq!(laid, [(0, 8), (8, 14), (22, 16)]);
    }

    #[test]
    fn stretches_are_taken_in_any_order_and_refused_where_they_share_a_step() {
        let stretches = [in_meter(120, 168, 6, 8), in_meter(64, 120, 7, 8)];
        let reversed = [stretches[1], stretches[0]];
        assert_eq!(
            BarMap::new(TimeSignature::COMMON, &stretches),
            BarMap::new(TimeSignature::COMMON, &reversed)
        );
        let sharing = [in_meter(0, 28, 7, 8), in_meter(14, 40, 3, 4)];
        assert_eq!(
            BarMap::new(TimeSignature::COMMON, &sharing),
            Err(Overlapping { at: 14 })
        );
        // A stretch of no steps changes nothing, and one in the song's meter neither.
        for nothing in [
            in_meter(8, 8, 7, 8),
            in_meter(9, 3, 7, 8),
            in_meter(0, 64, 4, 4),
        ] {
            let map = BarMap::new(TimeSignature::COMMON, &[nothing]).unwrap();
            assert_eq!(map, BarMap::uniform(TimeSignature::COMMON));
        }
    }

    #[test]
    fn a_stretch_of_any_length_is_laid_without_counting_its_bars() {
        let long = 1 << 40;
        let map = BarMap::new(TimeSignature::COMMON, &[in_meter(0, long, 7, 8)]).unwrap();
        let in_seven = long.div_ceil(14) as usize;
        assert_eq!(map.bars_covering(long), in_seven);
        assert_eq!(map.bar_span(in_seven - 1).length_steps, (long % 14) as u32);
        assert_eq!(map.bar_start(in_seven), long);
        assert_eq!(map.bar_at_step(long + 16).bar, in_seven + 1);
        assert_eq!(map.bar_at_step(14 * 1_000 + 3).start_step, 14 * 1_000);
    }

    #[test]
    fn a_bar_past_what_a_number_holds_stops_at_the_end() {
        let seven = BarMap::new(TimeSignature::COMMON, &[in_meter(0, 70, 7, 8)]).unwrap();
        for map in [BarMap::uniform(TimeSignature::COMMON), seven] {
            assert_eq!(map.bar_span(usize::MAX).end_step(), u64::MAX);
            assert_eq!(map.next_bar_start(u64::MAX), u64::MAX);
            // The fewest bars that cover every step a number holds reach its end, and
            // one bar fewer does not.
            let covering = map.bars_covering(u64::MAX);
            assert_eq!(map.bar_end(covering - 1), u64::MAX);
            assert!(map.bar_end(covering - 2) < u64::MAX);
            assert_eq!(map.snap_bar_up(u64::MAX), u64::MAX);
            lists_the_bars_meeting(&map, u64::MAX - 40, u64::MAX);
        }
    }

    /// Asserts that the bars listed as meeting the steps from `start` to before `end`
    /// are the map's bars, one after another, from the bar holding `start` to the bar
    /// holding the step before `end`: each bar that holds one of the steps, once.
    fn lists_the_bars_meeting(map: &BarMap, start: u64, end: u64) {
        let spans = map.spans_in_step_range(start, end);
        let holds = |span: &BarSpan, step: u64| span.start_step <= step && step < span.end_step();
        assert!(
            spans.first().is_some_and(|first| holds(first, start))
                && spans.last().is_some_and(|last| holds(last, end - 1)),
            "{start}..{end}: {spans:?}"
        );
        for pair in spans.windows(2) {
            let (bar, start_step) = (pair[0].bar + 1, pair[0].end_step());
            assert_eq!(
                (pair[1].bar, pair[1].start_step),
                (bar, start_step),
                "{pair:?}"
            );
        }
        for span in spans {
            assert_eq!(span, map.bar_span(span.bar));
        }
    }

    #[test]
    fn the_bars_that_meet_some_steps_are_each_listed_once_in_order() {
        let stretches = [in_meter(8, 22, 7, 8), in_meter(40, 76, 3, 4)];
        let mixed = BarMap::new(TimeSignature::COMMON, &stretches).unwrap();
        for map in [BarMap::uniform(TimeSignature::COMMON), mixed] {
            for (start, end) in [
                (0, 1),
                (0, 16),
                (5, 9),
                (8, 22),
                (21, 23),
                (37, 41),
                (3, 100),
            ] {
                lists_the_bars_meeting(&map, start, end);
            }
            assert!(map.spans_in_step_range(9, 9).is_empty());
            assert!(map.spans_in_step_range(9, 3).is_empty());
        }
    }
}
