//! Shared transport coordinates for reviewing and keeping a recorded performance.

use super::{Take, MAX_IN_MEMORY_TAKE_EVENTS};
use cadence_model::live::PerformanceState;
use cadence_model::material::{BarMap, BarSpan};
use cadence_music::time::MAX_STEPS_PER_BAR;
use cadence_playback::timeline::Segment;
use anyhow::{ensure, Context, Result};
use std::ops::Range;
use std::sync::Arc;

/// Interactive summaries are bounded like the in-memory journal. This is over
/// 36 hours of 4/4 at 120 BPM. Offline replay does not build review cards.
const MAX_REVIEW_BARS: usize = MAX_IN_MEMORY_TAKE_EVENTS;

/// A bar on the performance clock, including a partial bar at the start.
/// The final downbeat may lie beyond the end of the recording.
#[derive(Clone, Debug)]
pub struct TakeBar {
    pub start: u64,
    pub until: u64,
    pub song_bar: Option<usize>,
}

/// One fold of the performance, shared by all bar and interval queries.
pub struct TakeReview {
    states: Vec<(u64, PerformanceState)>,
    bars: Vec<TakeBar>,
    end_step: u64,
}

impl TakeReview {
    pub fn bars(&self) -> &[TakeBar] {
        &self.bars
    }

    pub fn states(&self) -> &[(u64, PerformanceState)] {
        &self.states
    }

    pub fn state_at(&self, step: u64) -> &PerformanceState {
        let index = self.states.partition_point(|(from, _)| *from <= step);
        &self.states[index.saturating_sub(1)].1
    }

    /// Fractional card coordinate for a journal marker.
    pub fn position(&self, step: u64) -> f32 {
        let index = self.bars.partition_point(|bar| bar.until <= step);
        self.bars.get(index).map_or(index as f32, |bar| {
            index as f32 + step.saturating_sub(bar.start) as f32 / (bar.until - bar.start) as f32
        })
    }

    /// Inclusive one-based Take bars, clipped to the recorded half-open steps.
    pub fn selection(&self, first: usize, last: usize) -> Result<Range<u64>> {
        ensure!(
            first >= 1 && last >= first,
            "Bar range must be 1-based with start <= end"
        );
        let count = self.bars.len();
        ensure!(
            first <= count,
            "Take only has {count} bar(s); bar {first} is out of range"
        );
        let start = self.bars[first - 1].start;
        let end = self.bars[last.min(count) - 1].until.min(self.end_step);
        ensure!(start < end, "Selected take range is empty");
        Ok(start..end)
    }
}

impl Take {
    pub fn review(&self) -> Result<TakeReview> {
        ensure!(
            self.steps() <= MAX_REVIEW_BARS as u64 * MAX_STEPS_PER_BAR as u64,
            "Take exceeds {MAX_REVIEW_BARS} bars of interactive review; render offline"
        );
        let states = self.states()?;
        let mut bars = Vec::new();
        let mut start = self.header.start_step;
        let mut state_idx = states
            .partition_point(|(from, _)| *from <= start)
            .saturating_sub(1);
        let mut meter = states[state_idx].1.project.bar_map();
        loop {
            ensure!(
                bars.len() < MAX_REVIEW_BARS,
                "Take exceeds {MAX_REVIEW_BARS} bars of interactive review; render offline"
            );
            let state = &states[state_idx].1;
            let (_, span, mut until) = bar_at(state, &meter, start)?;
            // Edits and jumps can change the meter before the expected downbeat.
            // Controller and note changes inside the bar leave its duration alone.
            while let Some((step, next)) = states.get(state_idx + 1) {
                if *step > until || *step >= self.end_step {
                    break;
                }
                let prev = &states[state_idx].1;
                state_idx += 1;
                let new_project = !Arc::ptr_eq(&prev.project, &next.project);
                if new_project {
                    meter = next.project.bar_map();
                }
                if *step < until && (new_project || prev.timeline != next.timeline) {
                    let (at, changed, next_end) = bar_at(next, &meter, *step)?;
                    if changed.meter != span.meter || at == changed.start_step {
                        until = *step;
                    } else {
                        until = until.min(next_end);
                    }
                }
            }
            bars.push(TakeBar {
                start,
                until,
                song_bar: (span.bar < state.project.bars.get()).then_some(span.bar + 1),
            });
            if until >= self.end_step {
                break;
            }
            start = until;
        }
        Ok(TakeReview {
            states,
            bars,
            end_step: self.end_step,
        })
    }
}

fn bar_at(state: &PerformanceState, meter: &BarMap, step: u64) -> Result<(u64, BarSpan, u64)> {
    let seg = state
        .timeline
        .unwrap_or_else(|| Segment::new(0, 0, None, state.project.end));
    let length = meter.bar_start(state.project.bars.get());
    let song = seg
        .song_step(step, length)
        .or_else(|| seg.song_step_unbounded(step))
        .context("Invalid take timeline")?;
    ensure!(
        song <= u64::MAX - MAX_STEPS_PER_BAR as u64,
        "Take song position overflow"
    );
    let span = meter.bar_at_step(song);
    let until = step
        .checked_add(span.end_step() - song)
        .context("Take bar overflow")?;
    let until = seg
        .pass_end(step, length)
        .map_or(until, |wrap| wrap.min(until));
    Ok((song, span, until))
}
