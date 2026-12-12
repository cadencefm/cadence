//! Semantic Take deck view: bar-by-bar strip of heard performance, override/edit
//! markers, loop indicators, and range selection for `Action::KeepRange` / `Alt+c`.
use crate::state::{CachedTakeBar, TakeSummaryCache, TakeSummaryCacheKey};
use crate::App;
use cadence_core::take::{Take, TakeChange, TakeEvent, TakeHeader};

#[derive(Clone, Debug)]
pub struct TakeDeckView {
    pub take_armed: bool,
    pub active_recording: bool,
    pub take_capped: bool,
    pub recovery_required: bool,
    pub visual_selecting: bool,
    pub empty: bool,
    pub title: String,
    pub total_bars: usize,
    pub cursor_bar: usize,
    pub mark_range: Option<(usize, usize)>,
    pub bars: Vec<TakeBarSummary>,
    pub events: Vec<TakeEventMarker>,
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

fn take_cache_key(
    is_active: bool,
    take_generation: u64,
    header: &TakeHeader,
    events: &[TakeEvent],
    end_step: u64,
) -> (TakeSummaryCacheKey, u64, usize) {
    let steps_per_bar = header.project.time_signature.steps_per_bar().max(1) as u64;
    let total_bars = end_step
        .saturating_sub(header.start_step)
        .div_ceil(steps_per_bar)
        .max(1) as usize;
    let last = events.last();
    let p = header.project.as_ref();
    let key = TakeSummaryCacheKey {
        is_active,
        take_generation,
        header_fingerprint: (
            p.nodes.len(),
            p.lanes.len(),
            p.racks.len(),
            p.sections.len(),
            p.instances.len(),
        ),
        title: header.title.clone(),
        start_step: header.start_step,
        total_bars,
        steps_per_bar,
        event_count: events.len(),
        last_event_at: last.map(|e| e.at),
        last_event_label: last.map(|e| e.label.clone()),
        initial_active_len: header.active.len(),
        header_bpm_bits: header.project.bpm.as_f64().to_bits(),
        header_bars: header.project.bars.get(),
    };
    (key, steps_per_bar, total_bars)
}

fn build_cached_take_summary(
    key: TakeSummaryCacheKey,
    take: &Take,
    take_bar_steps: u64,
    total_bars: usize,
) -> TakeSummaryCache {
    let states = take.states().unwrap_or_default();
    let mut bars = Vec::with_capacity(total_bars);
    for bar_idx in 0..total_bars {
        let step = take.header.start_step + bar_idx as u64 * take_bar_steps;
        let bar_end = step + take_bar_steps;
        let st_idx = states
            .partition_point(|(from, _)| *from <= step)
            .saturating_sub(1);
        let (song_bar, in_loop, overrides, muted_lanes) =
            if let Some((_, state)) = states.get(st_idx) {
                let seg = state.timeline.unwrap_or_else(|| {
                    cadence_core::timeline::Segment::new(0, 0, None, state.project.end)
                });
                let song_len = state.project.arrangement_steps().max(1) as u64;
                let state_bar_map = state.project.bar_map();
                let sb = seg
                    .song_step(step, song_len)
                    .map(|s| state_bar_map.bar_at_step(s).bar + 1);
                let ovs: Vec<(usize, String)> = state
                    .active
                    .iter()
                    .map(|ov| {
                        let lane_idx = state
                            .project
                            .lanes
                            .iter()
                            .position(|l| l.id == ov.lane)
                            .unwrap_or(0);
                        let name = state
                            .project
                            .node(ov.entry.node)
                            .map_or_else(|| "?".into(), |n| n.display_name());
                        (lane_idx, name)
                    })
                    .collect();
                let muted = state
                    .project
                    .lanes
                    .iter()
                    .filter(|l| state.flags.lane_muted(l.id))
                    .count();
                (sb, seg.region.is_some(), ovs, muted)
            } else {
                (Some(bar_idx + 1), false, Vec::new(), 0)
            };
        let edited = take.events.iter().any(|ev| {
            ev.at >= step
                && ev.at < bar_end
                && matches!(
                    ev.change,
                    TakeChange::Edits { .. } | TakeChange::Replace { .. }
                )
        });
        bars.push(CachedTakeBar {
            take_bar: bar_idx + 1,
            song_bar,
            in_loop,
            overrides,
            edited,
            muted_lanes,
        });
    }

    let events = take
        .events
        .iter()
        .map(|ev| TakeEventMarker {
            bar_offset: ev.at.saturating_sub(take.header.start_step) as f32 / take_bar_steps as f32,
            label: ev.label.clone(),
            is_edit: matches!(
                ev.change,
                TakeChange::Edits { .. } | TakeChange::Replace { .. }
            ),
        })
        .collect();

    TakeSummaryCache {
        key,
        title: take.header.title.clone(),
        total_bars,
        bars,
        events,
    }
}

impl App {
    pub(super) fn build_take_view(&self) -> TakeDeckView {
        let take_armed = self.session.takes().armed;
        let active_recording = self.take_recording().is_some();
        let take_capped = self.take_capped();
        let visual_selecting = self.session.takes().visual_anchor.is_some();

        let meta = if let Some(journal) = &self.session.takes().active {
            let end_step = journal
                .end_step()
                .max(self.session.performance().next_step)
                .max(journal.start_step() + 1);
            Some((true, journal.header(), journal.events(), end_step))
        } else {
            self.session
                .takes()
                .last
                .as_ref()
                .map(|last| (false, &last.header, last.events.as_slice(), last.end_step))
        };

        let Some((is_active, header, events, end_step)) = meta else {
            self.session.takes().summary_cache.borrow_mut().take();
            return TakeDeckView {
                take_armed,
                active_recording,
                take_capped,
                recovery_required: false,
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

        let (key, take_bar_steps, total_bars) = take_cache_key(
            is_active,
            self.session.takes().generation,
            header,
            events,
            end_step,
        );
        let mut cache_slot = self.session.takes().summary_cache.borrow_mut();
        let hit = cache_slot.as_ref().is_some_and(|c| c.key == key);
        if !hit {
            let summary = if let Some(journal) = &self.session.takes().active {
                let snap = journal.snapshot(self.session.performance().next_step);
                build_cached_take_summary(key, &snap, take_bar_steps, total_bars)
            } else if let Some(last) = &self.session.takes().last {
                build_cached_take_summary(key, last, take_bar_steps, total_bars)
            } else {
                unreachable!()
            };
            *cache_slot = Some(summary);
        }
        let cached = cache_slot.as_ref().expect("populated take summary cache");
        let total_bars = cached.total_bars;
        let cursor_bar = self
            .session
            .takes()
            .cursor_bar
            .min(total_bars.saturating_sub(1));
        let mark_range = clamp_take_mark_range(
            self.session.takes().mark_start,
            self.session.takes().mark_end,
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
