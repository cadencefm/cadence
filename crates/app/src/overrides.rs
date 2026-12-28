//! Overrides: nodes launched over the arrangement on the single performance clock.
//! Releasing a lane brings its arrangement back, and Keep writes an override into
//! the arrangement as one undoable edit.
use super::*;
use crate::document::TransactionIds;
use cadence_core::material::{ContextMode, Launchable, VoiceSlots, MAX_BARS};
use cadence_core::music::EndRule;

mod keep;

/// A kept override can grow bar by bar under one undo entry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GrowingKeep {
    lane: Id,
    placement_id: Id,
    entry: Launchable,
    anchor: u64,
    start_step: u32,
    end_step: u32,
}

impl GrowingKeep {
    /// Both the first bar and subsequent extensions write the same authored
    /// placement and lift covered material into its owning section visit.
    fn write(
        &self,
        project: &Project,
        instances: &mut [cadence_core::material::SectionInstance],
        ids: &mut TransactionIds,
    ) -> Result<(Lane, usize)> {
        let mut lane = project
            .lane(self.lane)
            .context("Kept lane missing")?
            .clone();
        lane.placements.retain(|p| p.id != self.placement_id);
        let (phase, offset_steps) = match self.entry.phase {
            PhaseMode::Section => {
                let origin = project
                    .instance_at(u64::from(self.start_step))
                    .map_or(0, |(inst, _)| inst.start_step as i32);
                (
                    PhaseMode::Song,
                    self.entry
                        .offset_steps
                        .checked_sub(origin)
                        .context("Section offset exceeds the placement range")?,
                )
            }
            other => (other, self.entry.offset_steps),
        };
        apply_placement_span(
            &mut lane.placements,
            Placement {
                id: self.placement_id,
                node: self.entry.node,
                start_step: self.start_step as i32,
                length_steps: self.end_step - self.start_step,
                phase,
                offset_steps,
                context: ContextMode::Follow,
                voice: VoiceSlots::default(),
                exceptions: Vec::new(),
            },
            ids,
        )?;
        let lifted = crate::sections::lift_kept_under_sections(
            project,
            self.lane,
            &mut lane.placements,
            instances,
            (self.start_step, self.end_step),
            ids,
        )?;
        Ok((lane, lifted))
    }
}

/// Only the live growth planner can construct a continuation of the current undo entry.
pub(super) struct KeepExtension {
    revision: u64,
    edits: Vec<Edit>,
    next: GrowingKeeps,
}

impl KeepExtension {
    pub(super) fn into_parts(self) -> (u64, Vec<Edit>, GrowingKeeps) {
        (self.revision, self.edits, self.next)
    }
}

#[derive(Default)]
pub(crate) struct GrowingKeeps {
    revision: u64,
    spans: Vec<GrowingKeep>,
}

impl GrowingKeeps {
    pub(crate) fn clear(&mut self) {
        self.spans.clear();
    }

    pub(super) fn plan(
        &mut self,
        doc: &Document,
        perf: &cadence_core::live::Performance,
    ) -> Result<Option<KeepExtension>> {
        if self.spans.is_empty() {
            return Ok(None);
        }
        let seg = perf.heard_segment();
        if seg.region.is_some() || self.revision != doc.revision() {
            self.clear();
            return Ok(None);
        }
        // Never publish an extension ahead of its quantized initial placement.
        if perf
            .pending()
            .iter()
            .any(|p| matches!(p.change, cadence_core::live::Change::Song { .. }))
        {
            return Ok(None);
        }
        let bar_map = doc.project().bar_map();
        let max_steps = bar_map.bar_start(MAX_BARS).min(u64::from(u32::MAX)) as u32;
        let song_len = doc.project().arrangement_steps().max(1) as u64;
        let song_len_u32 = song_len.min(u64::from(max_steps)) as u32;
        let target_end_for = |keep: &GrowingKeep| -> u32 {
            match seg.end {
                EndRule::Continue => bar_map
                    .snap_bar_up(seg.song_step_unbounded(perf.next_step).unwrap_or(0))
                    .min(u64::from(max_steps)) as u32,
                EndRule::Loop | EndRule::Stop => {
                    if let Some(heard) = seg.song_step(perf.next_step, song_len) {
                        let elapsed = perf.next_step.saturating_sub(keep.anchor.max(seg.from));
                        if heard >= u64::from(keep.start_step) && elapsed < song_len {
                            bar_map.snap_bar_up(heard).min(song_len) as u32
                        } else {
                            song_len_u32
                        }
                    } else {
                        song_len_u32
                    }
                }
            }
        };

        // Retain only keeps whose live override is still active and unchanged.
        self.spans.retain(|k| {
            perf.lane_state(k.lane)
                .is_some_and(|st| st.anchor == k.anchor && st.entry == k.entry)
        });
        if !self.spans.iter().any(|k| target_end_for(k) > k.end_step) {
            return Ok(None);
        }
        let mut ids = doc.transaction_ids();
        let mut edits = Vec::new();
        let mut max_end = song_len_u32;
        let mut updated = Vec::new();
        let mut instances = doc.project().instances.clone();

        for keep in &self.spans {
            let now_end = target_end_for(keep);
            if now_end <= keep.end_step {
                updated.push(keep.clone());
                continue;
            }
            let mut grown = keep.clone();
            grown.end_step = now_end;
            let (lane, _) = grown.write(doc.project(), &mut instances, &mut ids)?;
            edits.push(Edit::PutLane { lane });
            max_end = max_end.max(now_end);
            updated.push(grown);
        }

        if edits.is_empty() {
            return Ok(None);
        }
        edits.extend(crate::sections::changed_instances(doc.project(), instances));
        if u64::from(max_end) > song_len {
            edits.insert(
                0,
                Edit::SetBars {
                    bars: bar_map.bars_covering(u64::from(max_end)),
                },
            );
        }
        Ok(Some(KeepExtension {
            revision: self.revision,
            edits,
            next: GrowingKeeps {
                revision: self
                    .revision
                    .checked_add(1)
                    .context("Kept passage revision exhausted")?,
                spans: updated,
            },
        }))
    }
}

impl App {
    /// Whether any lane currently has an active node override over the arrangement.
    pub fn overriding(&self) -> bool {
        self.session().performance().overriding()
    }

    /// The song step a transport step maps to, or `None` past a continuing/stopping end.
    pub fn song_position_opt(&self, step: u64) -> Option<u64> {
        let length = self.doc().project().arrangement_steps().max(1) as u64;
        self.session()
            .performance()
            .timeline()
            .song_step(step, length)
    }

    /// Authoritative observed transport step for views: live audio step while playing,
    /// or `transport.next_step` while paused so cueing/rewinding reflects immediately.
    pub(crate) fn observed_transport_step(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
    ) -> u64 {
        if snapshot.playing {
            snapshot.absolute_step
        } else {
            self.session().performance().next_step
        }
    }

    /// Continuous sub-step song position for smooth 60/120fps playheads.
    /// Returns `None` during solo audition or past a continuing/stopping end.
    pub fn song_position_smooth(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
    ) -> Option<f64> {
        if self.is_solo_auditioning() {
            return None;
        }
        let step = self.observed_transport_step(snapshot);
        let song_step = self.song_position_opt(step)?;
        let frac = if snapshot.playing {
            f64::from(snapshot.step_fraction.clamp(0.0, 0.9999))
        } else {
            0.0
        };
        Some(song_step as f64 + frac)
    }

    /// The song position a transport step stands for (clamped to the last step
    /// past a continuing/stopping end when a numeric coordinate is required).
    pub fn song_position(&self, step: u64) -> u64 {
        let length = self.doc().project().arrangement_steps().max(1) as u64;
        self.session()
            .performance()
            .timeline()
            .song_step(step, length)
            .unwrap_or_else(|| length.saturating_sub(1))
    }

    /// The launchable nodes a lane can play, in lane order.
    pub fn lane_launchables(&self, lane: Id) -> Vec<Launchable> {
        self.lane(lane)
            .map(|l| l.launch.clone())
            .unwrap_or_default()
    }

    /// Look up one entry in a lane's launch list by zero-based index.
    pub(super) fn lane_launch_at(&self, lane: Id, index: usize) -> Result<Launchable> {
        self.lane(lane)
            .context("Lane missing")?
            .launch
            .get(index)
            .copied()
            .with_context(|| format!("No launch slot {} in this lane", index + 1))
    }

    /// The song step a lane's override is drawn from: where it landed in the
    /// current pass, or the start of the pass if it landed in an earlier one.
    pub fn override_from(&self, lane: Id) -> Option<u64> {
        let state = self.session().performance().lane_state(lane)?;
        let seg = self.session().performance().heard_segment();
        let now = self.session().performance().next_step;
        let length = self.doc().project().arrangement_steps().max(1) as u64;
        let song = seg.song_step(now, length)?;
        let floor = seg.region.map_or(0, |(start, _)| start);
        let elapsed = now.saturating_sub(state.anchor.max(seg.from));
        Some(song - elapsed.min(song.saturating_sub(floor)))
    }

    /// Launches and releases waiting to land on a lane: the song step each
    /// lands on, and the node a launch brings (`None` for a release).
    pub fn pending_on_lane(&self, lane: Id) -> Vec<(u64, Option<Id>)> {
        self.session()
            .performance()
            .pending()
            .iter()
            .filter_map(|p| match p.change {
                cadence_core::live::Change::Launch { lane: l, entry } if l == lane => {
                    Some((self.song_position(p.at), Some(entry.node)))
                }
                cadence_core::live::Change::Release { lane: l } if l == lane => {
                    Some((self.song_position(p.at), None))
                }
                _ => None,
            })
            .collect()
    }

    /// Gestures collected while staging that act on a lane, with the song
    /// step they would land on if fired now: the node a launch brings, or
    /// `None` for a release.
    pub fn staged_on_lane(&self, lane: Id) -> Vec<(u64, Option<Id>)> {
        let project = self.doc().project();
        let Some(staging) = self.session().staging() else {
            return Vec::new();
        };
        let Ok(at) = self
            .session()
            .performance()
            .boundary(project, project.timing.launch)
        else {
            return Vec::new();
        };
        let song = self.song_position(at);
        staging
            .iter()
            .filter_map(|change| match change {
                cadence_core::live::StagedChange::Launch { lane: l, entry } if *l == lane => {
                    Some((song, Some(entry.node)))
                }
                cadence_core::live::StagedChange::Release { lane: l } if *l == lane => {
                    Some((song, None))
                }
                _ => None,
            })
            .collect()
    }

    /// Song step where staged changes would land if fired now, when staging is active.
    pub fn staged_boundary_step(&self) -> Option<u64> {
        self.session().staging()?;
        let project = self.doc().project();
        let at = self
            .session()
            .performance()
            .boundary(project, project.timing.launch)
            .ok()?;
        Some(self.song_position(at))
    }

    /// Staged mute target for `lane`, if a mute/unmute gesture is collected for it.
    pub fn staged_lane_mute(&self, lane: Id) -> Option<bool> {
        self.session()
            .staging()?
            .iter()
            .rev()
            .find_map(|c| match c {
                cadence_core::live::StagedChange::Mute { lane: l, muted } if *l == lane => {
                    Some(*muted)
                }
                _ => None,
            })
    }

    /// Staged solo target for `lane`, if a solo/unsolo gesture is collected for it.
    pub fn staged_lane_solo(&self, lane: Id) -> Option<bool> {
        self.session()
            .staging()?
            .iter()
            .rev()
            .find_map(|c| match c {
                cadence_core::live::StagedChange::Solo { lane: l, solo } if *l == lane => {
                    Some(*solo)
                }
                _ => None,
            })
    }

    /// Staged launch `Launchable` for `lane`, if one is collected.
    pub fn staged_launch_on_lane(&self, lane: Id) -> Option<Launchable> {
        self.session()
            .staging()?
            .iter()
            .rev()
            .find_map(|c| match c {
                cadence_core::live::StagedChange::Launch { lane: l, entry } if *l == lane => {
                    Some(*entry)
                }
                _ => None,
            })
    }

    /// Whether a release gesture is currently staged for `lane`.
    pub fn staged_release_on_lane(&self, lane: Id) -> bool {
        self.session().staging().is_some_and(|s| {
            s.iter()
                .any(|c| matches!(c, cadence_core::live::StagedChange::Release { lane: l } if *l == lane))
        })
    }

    /// Staged section jump target ID, if one is collected.
    pub fn staged_section(&self) -> Option<Id> {
        self.session()
            .staging()?
            .iter()
            .rev()
            .find_map(|c| match c {
                cadence_core::live::StagedChange::JumpSection { section } => Some(*section),
                _ => None,
            })
    }

    /// Effective lane muted state accounting for any staged mute toggle on `lane`.
    pub(crate) fn effective_lane_muted(&self, lane: Id) -> bool {
        self.staged_lane_mute(lane)
            .unwrap_or_else(|| self.doc().flags().lane_muted(lane))
    }

    /// Effective lane solo state accounting for any staged solo toggle on `lane`.
    pub(crate) fn effective_lane_solo(&self, lane: Id) -> bool {
        self.staged_lane_solo(lane)
            .unwrap_or_else(|| self.doc().flags().lane_solo(lane))
    }

    /// Bars where a song edit waits to be heard.
    pub fn pending_edit_bars(&self) -> Vec<u64> {
        let bar_map = self.doc().project().bar_map();
        self.session()
            .performance()
            .pending()
            .iter()
            .filter(|p| matches!(p.change, cadence_core::live::Change::Song { .. }))
            .map(|p| bar_map.bar_at_step(self.song_position(p.at)).bar as u64)
            .collect()
    }

    /// The song step currently being heard.
    pub fn song_step_heard(&self) -> u64 {
        self.song_position(self.session().transport().step)
    }

    /// Keep a single lane's override: in a loop it fills the region; in song mode
    /// it starts at the override's first bar and grows with the playhead until
    /// released or stopped — all inside one undoable edit.
    pub(super) fn keep_override(&mut self, lane: Id) -> Result<Outcome> {
        ensure!(
            self.session().performance().lane_state(lane).is_some(),
            "This lane plays the arrangement; launch a node to keep"
        );
        self.keep_override_lanes(&[lane])
    }

    /// Keep every active lane's override in ONE single undoable transaction.
    pub(super) fn keep_all_overrides(&mut self) -> Result<Outcome> {
        let lanes: Vec<Id> = self
            .session()
            .performance()
            .active()
            .iter()
            .map(|a| a.lane)
            .collect();
        ensure!(!lanes.is_empty(), "Nothing is playing over the arrangement");
        self.keep_override_lanes(&lanes)
    }

    fn keep_override_lanes(&mut self, lanes: &[Id]) -> Result<Outcome> {
        let seg = self.session().performance().heard_segment();
        let in_song = seg.region.is_none();
        let bar_map = self.doc().project().bar_map();
        let song_len = self.doc().project().arrangement_steps().max(1) as u64;
        let max_steps = bar_map.bar_start(MAX_BARS).min(u64::from(u32::MAX)) as u32;

        let mut ids = self.doc().transaction_ids();
        let mut edits = Vec::new();
        let mut max_end: u32 = song_len.min(u64::from(u32::MAX)) as u32;
        let mut new_growing = Vec::new();
        let mut summary = Vec::new();
        let mut instances = self.doc().project().instances.clone();
        let mut lifted = 0usize;

        for &lane in lanes {
            let state = *self
                .session()
                .performance()
                .lane_state(lane)
                .context("This lane plays the arrangement; launch a node to keep")?;
            let entry = state.entry;
            ensure!(self.node(entry.node).is_some(), "Node missing");
            let (start, end) = match seg.region {
                Some((start, len)) => (start as u32, (start + len) as u32),
                None => match seg.end {
                    EndRule::Continue => {
                        let from = bar_map.snap_bar_down(
                            seg.song_step_unbounded(state.anchor.max(seg.from))
                                .unwrap_or(0),
                        ) as u32;
                        let now = bar_map.snap_bar_up(
                            seg.song_step_unbounded(self.session().performance().next_step)
                                .unwrap_or(u64::from(from)),
                        ) as u32;
                        let min_end = bar_map.bar_at_step(u64::from(from)).end_step() as u32;
                        let end = now.max(min_end).min(max_steps);
                        ensure!(
                            from < max_steps && end > from,
                            "Override is past the {MAX_BARS}-bar arrangement limit"
                        );
                        (from, end)
                    }
                    EndRule::Loop | EndRule::Stop => {
                        let song_len_u32 = song_len.min(u64::from(max_steps)) as u32;
                        let anchor_t = state.anchor.max(seg.from);
                        if let Some(song_now) =
                            seg.song_step(self.session().performance().next_step, song_len)
                        {
                            let elapsed = self
                                .session()
                                .performance()
                                .next_step
                                .saturating_sub(anchor_t);
                            let from_step = song_now - elapsed.min(song_now);
                            let from = bar_map.snap_bar_down(from_step) as u32;
                            let now_end = bar_map.snap_bar_up(song_now) as u32;
                            let min_end = bar_map.bar_at_step(u64::from(from)).end_step() as u32;
                            let end = now_end.max(min_end).min(song_len_u32);
                            (from, end)
                        } else {
                            let from_step = seg.song_step(anchor_t, song_len).unwrap_or(0);
                            let last_bar_start = bar_map
                                .bar_start(self.doc().project().bars.get().saturating_sub(1));
                            let from = bar_map.snap_bar_down(from_step).min(last_bar_start) as u32;
                            (from, song_len_u32)
                        }
                    }
                },
            };
            let keep = GrowingKeep {
                lane,
                placement_id: ids.allocate()?,
                entry,
                anchor: state.anchor,
                start_step: start,
                end_step: end,
            };
            let (lane, count) = keep.write(self.project(), &mut instances, &mut ids)?;
            lifted += count;
            let lane_name = lane.name.clone();
            edits.push(Edit::PutLane { lane });
            max_end = max_end.max(end);
            if in_song {
                new_growing.push(keep);
            }
            let node_name = self
                .node(entry.node)
                .map_or_else(|| "the node".into(), |n| n.display_name());
            let start_bar = (bar_map.bar_at_step(u64::from(start)).bar + 1) as u32;
            let end_bar = bar_map.bars_covering(u64::from(end)) as u32;
            summary.push((node_name, lane_name, start_bar, end_bar));
        }

        if u64::from(max_end) > song_len {
            edits.insert(
                0,
                Edit::SetBars {
                    bars: bar_map.bars_covering(u64::from(max_end)),
                },
            );
        }

        edits.extend(crate::sections::changed_instances(
            self.doc().project(),
            instances,
        ));
        let out = self.commit_transaction(edits)?;
        if in_song && self.session().performance().playing {
            let owners = self.owners();
            owners.session.begin_growth(GrowingKeeps {
                spans: new_growing,
                revision: owners.doc.revision(),
            });
        } else {
            self.session_mut().end_growth();
        }

        if summary.len() == 1 {
            let (node_name, lane_name, b0, b1) = &summary[0];
            self.set_status(if in_song && self.session().performance().playing {
                format!("Keeping {node_name} on {lane_name} from bar {b0} (growing…)")
            } else {
                format!("Kept {node_name} on {lane_name} in bars {b0}–{b1}")
            });
            if lifted > 0 {
                self.feedback_mut()
                    .append(" · as this section instance's own, over what its section plays");
            }
        } else {
            self.set_status(format!(
                "Kept {} lane overrides in one edit{}",
                summary.len(),
                if in_song && self.session().performance().playing {
                    " (growing…)"
                } else {
                    ""
                }
            ));
        }
        Ok(out)
    }

    /// Keep the selected performance as one undoable document transaction.
    pub(super) fn keep_take_range(&mut self, start_bar: usize, end_bar: usize) -> Result<Outcome> {
        let take = self
            .current_take()
            .context("No take has been recorded yet")?;
        let review = take.review()?;
        let range = review.selection(start_bar, end_bar)?;
        let clamped_end = end_bar.min(review.bars().len());
        let edits = keep::plan(self.doc(), self.workspace().arrange().step, &review, range)?;
        let selection = if start_bar == clamped_end {
            format!("take bar {start_bar}")
        } else {
            format!("take bars {start_bar}–{clamped_end}")
        };
        if edits.is_empty() {
            self.set_status(format!("Arrangement already matches {selection}"));
            return Ok(Outcome::default());
        }
        let forks = edits
            .iter()
            .filter(|e| matches!(e, Edit::PutNode { .. }))
            .count();
        let out = self.commit_transaction(edits)?;
        self.set_status(if forks > 0 {
            format!(
                "Kept {selection} (forked {forks} mid-take definition{})",
                if forks == 1 { "" } else { "s" }
            )
        } else {
            format!("Kept {selection} into arrangement")
        });
        Ok(out)
    }
}

/// Remove or split any existing placements overlapping `[start, end)`.
pub(crate) fn clear_placement_range(
    placements: &mut Vec<Placement>,
    start: u32,
    end: u32,
    ids: &mut TransactionIds,
) -> Result<()> {
    let start_i = start as i32;
    let end_i = end as i32;
    let existing = std::mem::take(placements);
    for pl in existing {
        let (from, to) = (pl.start_step, pl.start_step + pl.length_steps as i32);
        if to <= start_i || from >= end_i {
            placements.push(pl);
            continue;
        }
        if from < start_i {
            placements.push(pl.trimmed(0, (start_i - from) as u32));
        }
        if to > end_i {
            let mut tail = pl.trimmed((end_i - from) as u32, (to - end_i) as u32);
            if from < start_i {
                tail.id = ids.allocate()?;
            }
            placements.push(tail);
        }
    }
    Ok(())
}

/// Insert an identified placement and allocate new identities only for split tails.
pub(crate) fn apply_placement_span(
    placements: &mut Vec<Placement>,
    incoming: Placement,
    ids: &mut TransactionIds,
) -> Result<()> {
    let start = incoming.start_step.max(0) as u32;
    let end = start + incoming.length_steps;
    clear_placement_range(placements, start, end, ids)?;
    placements.push(incoming);
    placements.sort_by_key(|p| p.start_step);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;

    #[test]
    fn keep_rejects_an_exhausted_split_without_replacing_the_playing_override() {
        let mut project = Project::demo();
        let lane = project.lanes[0].id;
        let entry = project.lanes[0].launch[1];
        project.lanes[0].placements[0].id = Id::MAX - 1;
        let mut app = App::new_in_memory(project.clone(), "keep.json".into()).unwrap();
        app.apply(Action::SetLoopRegion {
            start_step: 16,
            length_steps: 16,
        })
        .unwrap();
        app.apply(Action::Launch {
            lane,
            entry,
            at: Some(Boundary::Now),
        })
        .unwrap();
        let before = app.live_state();
        let revision = app.revision();
        let error = app
            .apply(Action::KeepOverride { lane: Some(lane) })
            .unwrap_err();
        assert!(error.to_string().contains("identity space exhausted"));
        assert_eq!(app.revision(), revision);
        assert_eq!(app.project(), &project);
        assert_eq!(app.live_state(), before);
        assert_eq!(app.doc().fresh_ids(1).unwrap(), [Id::MAX]);
    }

    #[test]
    fn keep_override_and_grow_respect_end_rule_loop_without_extending_song() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(4).unwrap();
        project.end = EndRule::Loop;
        project.timing.launch = Boundary::Now;
        project.sections.clear();
        project.instances.clear();
        project
            .modulations
            .retain(|m| !matches!(m.target, ParamRef::Section { .. }));
        for lane in &mut project.lanes {
            lane.placements.retain(|p| p.start_step < 64);
            for p in &mut lane.placements {
                let max_len = (64 - p.start_step).max(1) as u32;
                p.length_steps = p.length_steps.min(max_len);
            }
        }
        let lane0 = project.lanes[0].id;
        let node0 = project.lanes[0].placements[0].node;
        let mut app = App::new_in_memory(project, "keep-loop.json".into()).unwrap();

        app.apply(Action::Play { playing: true }).unwrap();
        // Advance past the 4-bar song end to the start of pass 2, bar 2 (next_step = 80 -> song bar 2, step 16).
        app.advance(4 * 16 + 16);
        assert_eq!(app.session().performance().next_step, 80);

        app.apply(Action::Launch {
            lane: lane0,
            entry: Launchable::new(node0),
            at: Some(Boundary::Now),
        })
        .unwrap();
        app.advance(16); // next_step = 96 (pass 2, bar 3 = song step 32)

        app.apply(Action::KeepOverride { lane: Some(lane0) })
            .unwrap();
        assert_eq!(
            app.project().bars.get(),
            4,
            "keeping an override on pass 2 under EndRule::Loop must not extend song length"
        );
        assert_eq!(app.session().takes().growing_keeps.spans.len(), 1);
        assert_eq!(app.session().takes().growing_keeps.spans[0].start_step, 16);
        assert_eq!(app.session().takes().growing_keeps.spans[0].end_step, 32);

        // Advance across the song end into pass 3: keep grows up to bar 4 (step 64) and stops.
        app.advance(48);
        assert_eq!(
            app.project().bars.get(),
            4,
            "growing keep under EndRule::Loop must never grow past the song's bar length"
        );
        assert_eq!(app.session().takes().growing_keeps.spans[0].end_step, 64);
    }
}
