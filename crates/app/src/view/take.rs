//! Semantic Take deck view: bar-by-bar strip of heard performance, override/edit
//! markers, loop indicators, and range selection for `Action::KeepRange` / `Alt+c`.
use crate::state::{CachedTakeBar, TakeSession, TakeSummaryCache, TakeSummaryCacheKey};
use crate::App;
use cadence_core::take::{Take, TakeChange};
use std::cell::Ref;

#[derive(Clone, Debug)]
pub struct TakeDeckView {
    pub take_armed: bool,
    pub active_recording: bool,
    pub take_capped: bool,
    pub recovery_required: bool,
    pub review_error: Option<String>,
    pub visual_selecting: bool,
    pub empty: bool,
    pub title: String,
    pub total_bars: usize,
    pub cursor_bar: usize,
    pub mark_range: Option<(usize, usize)>,
    pub bars: Vec<TakeBarSummary>,
    pub events: Vec<TakeEventMarker>,
}

pub(crate) fn take_length(bars: usize) -> String {
    match bars {
        0 => "Review unavailable".into(),
        1 => "1 bar".into(),
        _ => format!("{bars} bars"),
    }
}

pub(crate) fn take_description(bars: usize, changes: usize) -> String {
    let change_unit = if changes == 1 { "change" } else { "changes" };
    format!("{} · {changes} {change_unit}", take_length(bars))
}

impl TakeDeckView {
    pub fn badge(&self) -> String {
        if self.empty {
            if self.take_armed {
                "ARMED".into()
            } else {
                "UNARMED".into()
            }
        } else {
            let rec = if self.recovery_required && self.active_recording {
                "● REC · SAVE FAILED"
            } else if self.recovery_required {
                "SAVE FAILED"
            } else if self.take_capped {
                "● REC · CAPPED"
            } else if self.active_recording {
                "● REC"
            } else if self.take_armed {
                "SEALED · ARM"
            } else {
                "SEALED"
            };
            if self.review_error.is_some() {
                return format!("{rec} · Review unavailable");
            }
            let range = match self.mark_range {
                Some((a, b)) if self.visual_selecting => {
                    format!(" · VISUAL B{:02}–{:02}", a + 1, b + 1)
                }
                Some((a, b)) => format!(" · mark B{:02}–{:02}", a + 1, b + 1),
                None => format!(" · bar {:02}/{}", self.cursor_bar + 1, self.total_bars),
            };
            format!("{rec} · {}{range}", take_length(self.total_bars))
        }
    }

    pub(super) fn position_label(&self) -> String {
        if self.total_bars == 0 {
            return take_length(0);
        }
        format!("Bar {} of {}", self.cursor_bar + 1, self.total_bars)
    }

    pub fn footer(&self) -> String {
        if self.recovery_required {
            "Take held in memory · choose a save location".to_owned()
        } else if self.review_error.is_some() {
            "Save the take to render offline".into()
        } else if self.visual_selecting {
            match self.mark_range {
                Some((start, end)) if start != end => {
                    format!("Selection  ·  bars {}–{}", start + 1, end + 1)
                }
                _ => format!("Selection  ·  bar {}", self.cursor_bar + 1),
            }
        } else {
            self.position_label()
        }
    }
}

#[derive(Clone, Debug)]
pub struct TakeBarSummary {
    /// 1-based bar index inside the take.
    pub take_bar: usize,
    /// 1-based song bar heard during this take bar (if within arrangement).
    pub song_bar: Option<usize>,
    pub in_loop: bool,
    /// Active live overrides `(lane_index, node_name)` audible in this bar.
    pub overrides: Vec<(usize, String)>,
    pub edited: bool,
    pub muted_lanes: usize,
    pub selected: bool,
    pub in_mark: bool,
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

impl App {
    /// The song bar heard during bar `bar` of the take, counted from 0. A take that ran past the
    /// end of the song has bars without one.
    pub(crate) fn take_song_bar(&self, bar: usize) -> Option<usize> {
        let summary = self
            .session()
            .takes()
            .summary(self.session().performance().next_step)?;
        summary.bars.get(bar)?.song_bar?.checked_sub(1)
    }

    pub(crate) fn take_bar_count(&self) -> usize {
        self.session()
            .takes()
            .summary(self.session().performance().next_step)
            .map_or(0, |summary| summary.bars.len())
    }

    pub(super) fn build_take_view(&self) -> TakeDeckView {
        let take_armed = self.session().takes().armed;
        let active_recording = self.take_recording().is_some();
        let take_capped = self.take_capped();
        let visual_selecting = self.session().takes().visual_anchor.is_some();

        let Some(cached) = self
            .session()
            .takes()
            .summary(self.session().performance().next_step)
        else {
            return TakeDeckView {
                take_armed,
                active_recording,
                take_capped,
                recovery_required: false,
                review_error: None,
                visual_selecting: false,
                empty: true,
                title: self.project().title.to_string(),
                total_bars: 0,
                cursor_bar: 0,
                mark_range: None,
                bars: Vec::new(),
                events: Vec::new(),
            };
        };

        let total_bars = cached.bars.len();
        let cursor_bar = self
            .session()
            .takes()
            .cursor_bar
            .min(total_bars.saturating_sub(1));
        let mark_range = clamp_take_mark_range(
            self.session().takes().mark_start,
            self.session().takes().mark_end,
            cursor_bar,
            total_bars,
        );
        let bars = cached
            .bars
            .iter()
            .enumerate()
            .map(|(bar_idx, b)| TakeBarSummary {
                take_bar: b.take_bar,
                song_bar: b.song_bar,
                in_loop: b.in_loop,
                overrides: b.overrides.clone(),
                edited: b.edited,
                muted_lanes: b.muted_lanes,
                selected: bar_idx == cursor_bar,
                in_mark: mark_range.is_some_and(|(a, b)| (a..=b).contains(&bar_idx)),
            })
            .collect();

        TakeDeckView {
            take_armed,
            active_recording,
            take_capped,
            recovery_required: self.takes().recovery_notice().is_some(),
            review_error: cached.review_error.clone(),
            visual_selecting,
            empty: false,
            title: cached.title.clone(),
            total_bars,
            cursor_bar,
            mark_range,
            bars,
            events: cached.events.clone(),
        }
    }
}

fn clamp_take_mark_range(
    mark_start: Option<usize>,
    mark_end: Option<usize>,
    cursor_bar: usize,
    total_bars: usize,
) -> Option<(usize, usize)> {
    let max_bar = total_bars.checked_sub(1)?;
    match (mark_start, mark_end) {
        (Some(a), Some(b)) => Some((a.min(b).min(max_bar), a.max(b).min(max_bar))),
        (Some(a), None) => Some((
            a.min(cursor_bar).min(max_bar),
            a.max(cursor_bar).min(max_bar),
        )),
        (None, Some(b)) => Some((
            b.min(cursor_bar).min(max_bar),
            b.max(cursor_bar).min(max_bar),
        )),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_take_mark_range_handles_zero_bars_without_underflow() {
        assert_eq!(clamp_take_mark_range(Some(0), Some(3), 0, 0), None);
        assert_eq!(clamp_take_mark_range(Some(2), None, 1, 0), None);
        assert_eq!(clamp_take_mark_range(None, Some(1), 0, 0), None);
        assert_eq!(clamp_take_mark_range(Some(4), Some(1), 0, 3), Some((1, 2)));
    }
}
