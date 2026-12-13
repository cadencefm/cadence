//! Immutable review data for a take at the current transport position.
use super::{LiveSession, TakeSession};
use cadence_core::take::{Take, TakeChange};
use std::cell::Ref;

/// Cached per-bar take summary data (independent of `cursor_bar` and `mark_range`)
/// so 60 Hz Take deck projections skip `Take::clone()` and `Take::states()` replays.
#[derive(Clone, Debug)]
pub(crate) struct CachedTakeBar {
    pub take_bar: usize,
    pub song_bar: Option<usize>,
    pub in_loop: bool,
    pub overrides: Vec<(usize, String)>,
    pub edited: bool,
    pub muted_lanes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TakeSummaryCacheKey {
    take_generation: u64,
    event_count: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct TakeSummaryCache {
    key: TakeSummaryCacheKey,
    valid_through: u64,
    pub review_error: Option<String>,
    pub title: String,
    pub bars: Vec<CachedTakeBar>,
    pub events: Vec<TakeEventMarker>,
}

#[derive(Clone, Debug)]
pub struct TakeEventMarker {
    pub bar_offset: f32,
    pub label: String,
    pub is_edit: bool,
}

fn build_cached_take_summary(key: TakeSummaryCacheKey, take: &Take) -> TakeSummaryCache {
    let title = take.header.title.clone();
    let review = match take.review() {
        Ok(review) => review,
        Err(error) => {
            // A recording can grow beyond the interactive timeline while the
            // journal remains playable offline. Keep saving available.
            return TakeSummaryCache {
                key,
                valid_through: u64::MAX,
                title,
                bars: Vec::new(),
                review_error: Some(error.to_string()),
                events: Vec::new(),
            };
        }
    };
    let mut bars = Vec::with_capacity(review.bars().len());
    for (bar_idx, bar) in review.bars().iter().enumerate() {
        let state = review.state_at(bar.start);
        let overrides = state
            .active
            .iter()
            .filter_map(|ov| {
                let lane = state.project.lanes.iter().position(|l| l.id == ov.lane)?;
                let node = state.project.node(ov.entry.node)?;
                Some((lane, node.display_name()))
            })
            .collect();
        let first = take.events.partition_point(|event| event.at < bar.start);
        let edited = take.events[first..]
            .iter()
            .take_while(|event| event.at < bar.until)
            .any(|event| {
                matches!(
                    event.change,
                    TakeChange::Edits { .. } | TakeChange::Replace { .. }
                )
            });
        bars.push(CachedTakeBar {
            take_bar: bar_idx + 1,
            song_bar: bar.song_bar,
            in_loop: state.timeline.is_some_and(|seg| seg.region.is_some()),
            overrides,
            edited,
            muted_lanes: state
                .project
                .lanes
                .iter()
                .filter(|l| state.flags.lane_muted(l.id))
                .count(),
        });
    }
    let events = take
        .events
        .iter()
        .map(|event| TakeEventMarker {
            bar_offset: review.position(event.at),
            label: event.label.clone(),
            is_edit: matches!(
                event.change,
                TakeChange::Edits { .. } | TakeChange::Replace { .. }
            ),
        })
        .collect();
    TakeSummaryCache {
        key,
        review_error: None,
        valid_through: review.bars().last().map_or(take.end_step, |bar| bar.until),
        title,
        bars,
        events,
    }
}

impl LiveSession {
    pub(crate) fn take_summary(&self) -> Option<Ref<'_, TakeSummaryCache>> {
        self.takes.summary(self.perf.next_step)
    }
}

impl TakeSession {
    fn summary(&self, next_step: u64) -> Option<Ref<'_, TakeSummaryCache>> {
        let (event_count, end_step) = if let Some(journal) = &self.active {
            (
                journal.len(),
                journal
                    .end_step()
                    .max(next_step)
                    .max(journal.start_step().saturating_add(1)),
            )
        } else {
            let last = self.last.as_ref()?;
            (last.events.len(), last.end_step)
        };

        // Events append to an active journal. Loading, sealing, starting and
        // discarding all invalidate the generation.
        let key = TakeSummaryCacheKey {
            take_generation: self.generation,
            event_count,
        };
        let hit = self
            .summary_cache
            .borrow()
            .as_ref()
            .is_some_and(|c| c.key == key && end_step <= c.valid_through);
        if !hit {
            let summary = match &self.active {
                Some(journal) => build_cached_take_summary(key, &journal.snapshot(next_step)),
                None => build_cached_take_summary(key, self.last.as_ref()?),
            };
            self.summary_cache.replace(Some(summary));
        }
        Ref::filter_map(self.summary_cache.borrow(), Option::as_ref).ok()
    }
}
