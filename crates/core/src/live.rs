//! What is playing right now: the live performance state, each lane's override,
//! live flags, timeline segments, and changes waiting for their boundary.
//!
//! Live state is not authored. It never enters undo history or changes the
//! song revision. Song edits made while performing are applied to the document
//! at once (so editors show them), and the performance records the document
//! snapshot to be *heard* from the change's boundary.
mod notes;
mod strip;

pub(crate) use notes::Window;
use notes::WindowNotes;

use crate::material::{
    Audition, Boundary, Edit, Id, Launchable, LiveFlags, LiveSegment, Override, Project,
    LIVE_RING_STEPS,
};
use crate::params::ParamRef;
use crate::rack::RackPatch;
use crate::score::ScoreWindow;
use crate::timeline::{Segment, Timeline};
use anyhow::Result;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum Change {
    /// The document as it sounds from the boundary.
    Song {
        project: Arc<Project>,
        edits: Option<Arc<[Edit]>>,
    },
    /// Live lane/channel mute and solo flags heard from the boundary.
    Flags {
        flags: LiveFlags,
    },
    Launch {
        lane: Id,
        entry: Launchable,
    },
    /// Arrangement timeline segment heard from the boundary.
    Timeline {
        segment: Segment,
    },
    Release {
        lane: Id,
    },
    ReleaseAll,
    /// A live value for any valid parameter address, heard in place of its written or
    /// driven value, or its release back to written/driven state when `value` is `None`.
    LiveValue {
        target: ParamRef,
        value: Option<f32>,
    },
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub id: u64,
    pub at: u64,
    pub change: Change,
    pub label: String,
}

/// A gesture collected while staging, fired with the others on one boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagedChange {
    Launch { lane: Id, entry: Launchable },
    Release { lane: Id },
    Mute { lane: Id, muted: bool },
    Solo { lane: Id, solo: bool },
    JumpSection { section: Id },
}

impl StagedChange {
    pub fn label(&self, project: &Project) -> String {
        let lane = |id| project.lane(id).map_or("?".to_string(), |l| l.name.clone());
        match self {
            Self::Launch { lane: id, entry } => {
                format!("launch {} in {}", project.node_name(entry.node), lane(*id))
            }
            Self::Release { lane: id } => format!("release {}", lane(*id)),
            Self::Mute { lane: id, muted } => {
                format!("{} {}", if *muted { "mute" } else { "unmute" }, lane(*id))
            }
            Self::Solo { lane: id, solo } => {
                format!("{} {}", if *solo { "solo" } else { "unsolo" }, lane(*id))
            }
            Self::JumpSection { section } => format!(
                "jump to {}",
                project
                    .sections
                    .iter()
                    .find(|s| s.id == *section)
                    .map_or("?", |s| s.name.as_str())
            ),
        }
    }
}

/// A change that has been heard, with the transport step it landed on.
#[derive(Clone, Debug)]
pub struct Landed {
    pub at: u64,
    pub change: Change,
    pub label: String,
}

/// Complete performance state at one instant, folded identically by live
/// playback and take replay.
#[derive(Clone, Debug)]
pub struct PerformanceState {
    pub project: Arc<Project>,
    pub flags: LiveFlags,
    pub active: Vec<Override>,
    pub timeline: Option<Segment>,
    /// Live values overriding any valid address (sound or score, written or driven).
    pub live_values: Vec<(ParamRef, f32)>,
}

impl PerformanceState {
    pub fn apply(&mut self, at: u64, change: &Change) {
        match change {
            Change::Timeline { segment } => self.timeline = Some(*segment),
            Change::Song { project, .. } => {
                // A live control may already address a lane scheduled for a
                // later boundary. Retire it only when this change removes it.
                self.live_values.retain(|(target, _)| {
                    project.validate_address(*target).is_ok()
                        || self.project.validate_address(*target).is_err()
                });
                self.project = Arc::clone(project);
                self.active.retain(|a| self.project.override_valid(a));
                if let Some(seg) = &mut self.timeline {
                    seg.end = self.project.end;
                }
            }
            Change::Flags { flags } => self.flags = flags.clone(),
            Change::Launch { lane, entry } => {
                launch_into(&self.project, &mut self.active, *lane, *entry, at);
            }
            Change::Release { lane } => self.active.retain(|a| a.lane != *lane),
            Change::ReleaseAll => self.active.clear(),
            Change::LiveValue { target, value } => {
                self.live_values.retain(|(other, _)| other != target);
                if let Some(value) = value.filter(|v| v.is_finite()) {
                    self.live_values.push((*target, value));
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Performance {
    /// Last single-segment reading. Cloned candidates share it until publication.
    notes: Option<Arc<WindowNotes>>,
    /// Landed state after every change reached by the transport.
    state: PerformanceState,
    /// Landed plus pending timeline segments, for O(log n) future step queries.
    timeline: Timeline,
    /// Waiting changes, in the order they were made.
    pending: Arc<Vec<Pending>>,
    /// Transient node audition layered on (or soloed on) the ring.
    /// Never recorded in takes and never kept by Keep.
    pub audition: Option<Audition>,
    /// The transport step triggered next.
    pub next_step: u64,
    pub playing: bool,
    /// First step of the compiled ring window.
    pub base: u64,
    /// Increments with every live change; separate from the song revision.
    pub sequence: u64,
    next_id: u64,
    /// The last node each lane launched, for toggling it back on.
    pub last_launch: Vec<(Id, Launchable)>,
}

impl Performance {
    pub fn new(project: &Project) -> Self {
        Self::new_with_flags(project, LiveFlags::default())
    }

    pub fn new_with_flags(project: &Project, flags: LiveFlags) -> Self {
        let initial = Segment::new(0, 0, None, project.end);
        Self {
            notes: None,
            state: PerformanceState {
                project: Arc::new(project.clone()),
                flags,
                active: Vec::new(),
                timeline: Some(initial),
                live_values: Vec::new(),
            },
            timeline: Timeline::new(initial),
            pending: Arc::default(),
            audition: None,
            next_step: 0,
            playing: false,
            base: 0,
            sequence: 0,
            next_id: 1,
            last_launch: Vec::new(),
        }
    }

    pub fn overriding(&self) -> bool {
        !self.state.active.is_empty()
    }

    pub fn heard(&self) -> &Project {
        &self.state.project
    }

    /// Share the exact project installed at an immediate change boundary.
    pub fn heard_snapshot(&self) -> Arc<Project> {
        Arc::clone(&self.state.project)
    }

    pub fn heard_flags(&self) -> &LiveFlags {
        &self.state.flags
    }

    pub fn active(&self) -> &[Override] {
        &self.state.active
    }

    pub fn clear_active(&mut self) {
        self.state.active.clear();
    }

    pub fn heard_segment(&self) -> Segment {
        self.state
            .timeline
            .unwrap_or_else(|| Segment::new(0, 0, None, self.state.project.end))
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Preparing a live ride borrows the queued song changes until a mutation
    /// needs its own queue. Edit batches remain shared even after a split.
    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    pub fn pending_timeline(&self) -> Option<(u64, Segment)> {
        self.pending.iter().rev().find_map(|p| match p.change {
            Change::Timeline { segment } => Some((p.at, segment)),
            _ => None,
        })
    }

    pub fn set_segment(&mut self, segment: Segment) {
        self.state.timeline = Some(segment);
        self.rebuild_timeline();
        self.sequence += 1;
    }

    fn rebuild_timeline(&mut self) {
        let mut tl = Timeline::new(self.heard_segment());
        let mut remaps: Vec<Segment> = self
            .pending
            .iter()
            .filter_map(|p| match p.change {
                Change::Timeline { segment } => Some(segment),
                _ => None,
            })
            .collect();
        remaps.sort_by_key(|s| s.from);
        for segment in remaps {
            tl.remap(segment);
        }
        self.timeline = tl;
    }

    /// Saving changes the base directory of the whole performance without
    /// landing a launch or creating a musical change in the take.
    pub fn relocate_samples(&mut self, paths: &crate::assets::SampleRelocation) {
        paths.apply_to_project(Arc::make_mut(&mut self.state.project));
        let mut previous = &self.state.project;
        for pending in Arc::make_mut(&mut self.pending) {
            if let Change::Song { project, edits } = &mut pending.change {
                paths.apply_to_project(Arc::make_mut(project));
                strip::retain_replay_edits(previous, edits, project);
                previous = project;
            }
        }
        self.notes = None;
    }

    /// Forget pending changes and treat `project` and `flags` as heard now.
    pub fn reset_heard(&mut self, project: &Project, flags: &LiveFlags) {
        self.pending = Arc::default();
        self.update_heard_project(project, flags);
    }

    /// Treat `project` and `flags` as heard now while preserving any pending live changes.
    pub fn update_heard_project(&mut self, project: &Project, flags: &LiveFlags) {
        self.state.project = Arc::new(project.clone());
        self.state.flags = flags.clone();
        self.state.active.retain(|a| project.override_valid(a));
        self.state
            .live_values
            .retain(|(target, _)| project.validate_address(*target).is_ok());
        if let Some(seg) = &mut self.state.timeline {
            seg.end = project.end;
        }
        for pending in Arc::make_mut(&mut self.pending) {
            if let Change::Timeline { segment } = &mut pending.change {
                segment.end = project.end;
            }
        }
        self.rebuild_timeline();
        self.sequence += 1;
    }

    /// Apply Rack mute/solo state immediately onto heard flags and onto any queued
    /// `Change::Flags` without disturbing lane flags or landing pending launches/timeline remaps.
    pub fn apply_rack_flags(&mut self, flags: &LiveFlags) {
        fn copy_rack_flags(dst: &mut LiveFlags, src: &LiveFlags) {
            dst.muted_racks = src.muted_racks.clone();
            dst.solo_racks = src.solo_racks.clone();
            dst.master_muted = src.master_muted;
        }
        copy_rack_flags(&mut self.state.flags, flags);
        for pending in Arc::make_mut(&mut self.pending) {
            if let Change::Flags { flags: queued } = &mut pending.change {
                copy_rack_flags(queued, flags);
            }
        }
        self.sequence += 1;
    }

    /// The step a change made now lands on.
    pub fn boundary(&self, project: &Project, boundary: Boundary) -> Result<u64> {
        if !self.playing {
            return Ok(self.next_step);
        }
        let next = self.next_step;
        let Some((previous, upcoming)) = boundary.previous_and_upcoming(project, next)? else {
            return Ok(next);
        };
        if next > 0 && upcoming > next {
            // A press just after a boundary usually meant that boundary.
            let missed = next - previous;
            if missed <= u64::from(project.timing.late_tolerance_steps) && previous != upcoming {
                return Ok(previous);
            }
        }
        Ok(upcoming)
    }

    fn lane_of(change: &Change) -> Option<Id> {
        match change {
            Change::Launch { lane, .. } | Change::Release { lane } => Some(*lane),
            _ => None,
        }
    }

    /// Queue a change. Song and flag changes never overtake one another. A
    /// launch or release replaces any pending launch or release for the same lane.
    pub fn enqueue(&mut self, at: u64, mut change: Change, label: String) -> u64 {
        let mut at = at;
        match &mut change {
            Change::Song { .. } => {
                if let Some(last) = self
                    .pending
                    .iter()
                    .filter(|p| matches!(p.change, Change::Song { .. }))
                    .map(|p| p.at)
                    .max()
                {
                    at = at.max(last);
                }
            }
            Change::Flags { .. } => {
                if let Some(last) = self
                    .pending
                    .iter()
                    .filter(|p| matches!(p.change, Change::Flags { .. }))
                    .map(|p| p.at)
                    .max()
                {
                    at = at.max(last);
                }
            }
            Change::ReleaseAll => Arc::make_mut(&mut self.pending)
                .retain(|p| !matches!(p.change, Change::Launch { .. } | Change::Release { .. })),
            // One timeline remap waits at a time: the newest replaces it.
            Change::Timeline { segment } => {
                Arc::make_mut(&mut self.pending)
                    .retain(|p| !matches!(p.change, Change::Timeline { .. }));
                segment.leaves = self.passage_before(segment.from);
            }
            _ => {
                if let Some(lane) = Self::lane_of(&change) {
                    Arc::make_mut(&mut self.pending)
                        .retain(|p| Self::lane_of(&p.change) != Some(lane));
                }
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let is_timeline = matches!(change, Change::Timeline { .. });
        Arc::make_mut(&mut self.pending).push(Pending {
            id,
            at,
            change,
            label,
        });
        if is_timeline {
            self.rebuild_timeline();
        }
        self.sequence += 1;
        id
    }

    /// How many steps the loop or section that leads up to `transport` lasts, or the whole song
    /// outside both. Past the song's end there is none.
    fn passage_before(&self, transport: u64) -> Option<u64> {
        let project = &self.state.project;
        let song_length = project.arrangement_steps() as u64;
        let segment = self.heard_segment();
        let step = segment.song_step(transport.checked_sub(1)?, song_length)?;
        let looped = segment
            .region
            .filter(|&(start, length)| (start..start + length).contains(&step))
            .map(|(_, length)| length);
        let section = || {
            project
                .instance_at(step)
                .map(|(_, section)| u64::from(section.length_steps))
        };
        Some(looped.or_else(section).unwrap_or(song_length))
    }

    /// Cancel the most recent pending change, or all of them.
    pub fn cancel(&mut self, all: bool) -> Vec<Pending> {
        let cancelled = if all {
            Arc::unwrap_or_clone(std::mem::take(&mut self.pending))
        } else {
            Arc::make_mut(&mut self.pending).pop().into_iter().collect()
        };
        if !cancelled.is_empty() {
            self.rebuild_timeline();
            self.sequence += 1;
        }
        cancelled
    }

    /// Cancel specific pending changes by id and rebuild the timeline.
    pub fn remove_pending(&mut self, ids: &[u64]) -> bool {
        let before = self.pending.len();
        Arc::make_mut(&mut self.pending).retain(|p| !ids.contains(&p.id));
        if self.pending.len() != before {
            self.rebuild_timeline();
            self.sequence += 1;
            true
        } else {
            false
        }
    }

    /// Cancel any pending timeline remaps without affecting other pending changes.
    pub fn cancel_pending_timeline(&mut self) -> bool {
        let before = self.pending.len();
        Arc::make_mut(&mut self.pending).retain(|p| !matches!(p.change, Change::Timeline { .. }));
        if self.pending.len() != before {
            self.rebuild_timeline();
            self.sequence += 1;
            true
        } else {
            false
        }
    }

    fn ordered(&self) -> Vec<&Pending> {
        let mut ordered: Vec<_> = self.pending.iter().collect();
        ordered.sort_by_key(|p| p.at);
        ordered
    }

    /// Land every change the transport has reached. Paused, a change lands
    /// immediately.
    pub fn land_due(&mut self) -> Vec<Landed> {
        let reached = |at: u64| at < self.next_step || !self.playing && at <= self.next_step;
        if !self.pending.iter().any(|p| reached(p.at)) {
            return Vec::new();
        }
        let mut due: Vec<Pending> = Vec::new();
        let mut kept = Vec::new();
        for pending in Arc::unwrap_or_clone(std::mem::take(&mut self.pending)) {
            if reached(pending.at) {
                due.push(pending);
            } else {
                kept.push(pending);
            }
        }
        self.pending = Arc::new(kept);
        due.sort_by_key(|p| p.at);
        let mut landed = Vec::new();
        for pending in due {
            self.state.apply(pending.at, &pending.change);
            if let Change::Launch { lane, entry } = pending.change {
                self.last_launch.retain(|(l, _)| *l != lane);
                self.last_launch.push((lane, entry));
            }
            landed.push(Landed {
                at: pending.at,
                change: pending.change,
                label: pending.label,
            });
        }
        if !landed.is_empty() {
            self.rebuild_timeline();
            self.sequence += 1;
        }
        landed
    }

    /// Land everything now, as when a change cannot wait for the timeline.
    pub fn land_all(&mut self) -> Vec<Landed> {
        let now = self.next_step;
        for pending in Arc::make_mut(&mut self.pending) {
            pending.at = pending.at.min(now);
            if let Change::Timeline { segment } = &mut pending.change {
                segment.from = segment.from.min(now);
            }
        }
        let playing = self.playing;
        self.playing = false;
        let landed = self.land_due();
        self.playing = playing;
        landed
    }

    /// The live value of `target`, if it has one.
    pub fn live_value(&self, target: ParamRef) -> Option<f32> {
        self.state
            .live_values
            .iter()
            .find(|(other, _)| *other == target)
            .map(|(_, value)| *value)
    }

    /// Every live value now heard.
    pub fn live_values(&self) -> &[(ParamRef, f32)] {
        &self.state.live_values
    }

    /// Give `target` a live value, or release it with `None`. A live value is heard at
    /// once rather than on a boundary: it is a hand on a control, not a musical event.
    pub fn set_live_value(
        &mut self,
        target: ParamRef,
        value: Option<f32>,
        label: String,
    ) -> Landed {
        let change = Change::LiveValue { target, value };
        self.state.apply(self.next_step, &change);
        self.sequence += 1;
        Landed {
            at: self.next_step,
            change,
            label,
        }
    }

    /// Activity a lane will have once every pending change lands.
    pub fn expected(&self) -> Vec<Override> {
        let mut state = self.state.clone();
        for pending in self.ordered() {
            state.apply(pending.at, &pending.change);
        }
        state.active
    }

    pub fn last_launch(&self, lane: Id) -> Option<Launchable> {
        self.last_launch
            .iter()
            .find(|(l, _)| *l == lane)
            .map(|(_, entry)| *entry)
    }

    pub fn lane_state(&self, lane: Id) -> Option<&Override> {
        self.state.active.iter().find(|a| a.lane == lane)
    }

    pub fn pending_for_lane(&self, lane: Id) -> impl Iterator<Item = &Pending> + '_ {
        self.pending
            .iter()
            .filter(move |p| Self::lane_of(&p.change) == Some(lane))
    }

    /// Whether the compiled ring window no longer covers `next_step` with sufficient
    /// lookahead (either `next_step` moved into the second half of the ring or rewound
    /// before `self.base`).
    pub fn needs_extension(&self) -> bool {
        self.next_step < self.base
            || self.next_step.saturating_sub(self.base) >= LIVE_RING_STEPS / 2
    }

    /// Compile the ring window starting at the bar of the step last played using the
    /// default empty groove bank.
    pub fn compile(
        &mut self,
        statics: &Project,
        current_flags: &LiveFlags,
        audition_patch: Option<RackPatch>,
    ) -> Result<ScoreWindow> {
        self.compile_with_grooves(
            statics,
            current_flags,
            audition_patch,
            std::sync::Arc::from([]),
        )
    }

    /// Compile the ring window starting at the bar of the step last played with an explicit
    /// compiled filter groove bank.
    pub fn compile_with_grooves(
        &mut self,
        statics: &Project,
        current_flags: &LiveFlags,
        audition_patch: Option<RackPatch>,
        filter_grooves: std::sync::Arc<[crate::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        let last = self.next_step.saturating_sub(1);
        let base = statics.bar_map().snap_bar_down(last);
        let mut owned: Vec<(u64, PerformanceState)> = vec![(0, self.state.clone())];
        for pending in self.ordered() {
            let (from, state) = owned.last_mut().expect("initial live state");
            if *from == pending.at {
                state.apply(pending.at, &pending.change);
            } else {
                let mut next = state.clone();
                next.apply(pending.at, &pending.change);
                owned.push((pending.at, next));
            }
        }
        let segments: Vec<LiveSegment<'_>> = owned
            .iter()
            .map(|(from, state)| LiveSegment {
                from: *from,
                song: &state.project,
                flags: &state.flags,
                active: &state.active,
                timeline: state.timeline,
                audition: self.audition,
                live_values: &state.live_values,
            })
            .collect();
        let window = notes::Window::for_performance(base, self.notes.as_deref());
        let audio = statics.compile_window(
            current_flags,
            window,
            &segments,
            audition_patch,
            filter_grooves,
        )?;
        self.notes = WindowNotes::remember(statics, self.audition, owned, base, &audio);
        self.base = base;
        Ok(audio)
    }
}

/// A lane starts a node by value, replacing what that lane was playing. Other lanes are
/// left alone, including lanes that play the same instrument.
pub(crate) fn launch_into(
    project: &Project,
    active: &mut Vec<Override>,
    lane: Id,
    entry: Launchable,
    at: u64,
) {
    if project.lane(lane).is_none() || project.node(entry.node).is_none() {
        return;
    }
    active.retain(|a| a.lane != lane);
    active.push(Override {
        lane,
        entry,
        anchor: at,
    });
    active.sort_by_key(|a| a.lane);
}

/// `bar.beat.step`, one-based, for a transport step under `bar_map`.
pub fn position_label_in(step: u64, bar_map: &crate::material::BarMap) -> String {
    bar_map.format_pos(step)
}

/// Beats (rounded up) until `at`, from the step about to play under `bar_map`.
pub fn beats_until_in(next_step: u64, at: u64, bar_map: &crate::material::BarMap) -> u64 {
    let spb = (bar_map.bar_at_step(next_step).meter.steps_per_beat() as u64).max(1);
    at.saturating_sub(next_step).div_ceil(spb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::RackRef;
    use crate::params::{ConductorSlotParam, RackParam, VoiceSlotParam};

    #[test]
    fn boundary_never_snaps_backward_on_exact_boundary_and_update_heard_preserves_pending() {
        let mut project = Project::demo();
        project.timing.late_tolerance_steps = 4;
        let mut perf = Performance::new(&project);
        perf.playing = true;

        // Exact beat boundary (step 4 with quantum=4, late_tolerance=4) must land on 4, NOT 0!
        perf.next_step = 4;
        assert_eq!(perf.boundary(&project, Boundary::Beat).unwrap(), 4);

        // One step past a beat boundary (step 5) snaps cleanly back to 4 within late tolerance.
        perf.next_step = 5;
        assert_eq!(perf.boundary(&project, Boundary::Beat).unwrap(), 4);

        // Exact bar boundary (step 16 with quantum=16, late_tolerance=4) stays on 16.
        perf.next_step = 16;
        assert_eq!(perf.boundary(&project, Boundary::Bar).unwrap(), 16);

        // update_heard_project updates heard project/flags while preserving pending live changes!
        perf.enqueue(
            32,
            Change::Launch {
                lane: project.lanes[0].id,
                entry: project.lanes[0].launch[0],
            },
            "launch".into(),
        );
        assert_eq!(perf.pending.len(), 1);
        let mut updated = project.clone();
        updated.bpm = crate::domain::Bpm::new(144.0).unwrap();
        let mut flags = LiveFlags::default();
        flags.set_lane_muted(project.lanes[1].id, true);
        perf.update_heard_project(&updated, &flags);
        assert_eq!(perf.heard().bpm.as_f64(), 144.0);
        assert!(perf.heard_flags().lane_muted(project.lanes[1].id));
        assert_eq!(
            perf.pending.len(),
            1,
            "update_heard_project must preserve pending live changes"
        );
    }

    #[test]
    fn live_values_retain_any_valid_sound_or_score_address_and_prune_removed_entities() {
        let project = Project::demo();
        let mut perf = Performance::new(&project);

        let sound_addr = ParamRef::Rack {
            rack: project.racks[0].id,
            param: RackParam::Cutoff,
        };
        let score_lane_addr = ParamRef::Lane {
            lane: project.lanes[0].id,
            slot: VoiceSlotParam::Dynamics,
        };
        let score_song_addr = ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        };
        let removed_lane_addr = ParamRef::Lane {
            lane: project.lanes[2].id,
            slot: VoiceSlotParam::Transpose,
        };

        perf.set_live_value(sound_addr, Some(0.42), "cutoff".into());
        perf.set_live_value(score_lane_addr, Some(0.75), "dynamics".into());
        perf.set_live_value(score_song_addr, Some(0.18), "feel".into());
        perf.set_live_value(removed_lane_addr, Some(0.5), "transpose".into());

        // Removing lane 3 invalidates only `removed_lane_addr`; undriven sound and score
        // addresses remain valid and are retained across song updates.
        let mut trimmed = project.clone();
        let removed_lane = trimmed.lanes[2].id;
        trimmed.ducks.retain(|d| d.source_lane != removed_lane);
        trimmed.lanes.retain(|l| l.id != removed_lane);

        perf.update_heard_project(&trimmed, &LiveFlags::default());
        assert_eq!(perf.live_value(sound_addr), Some(0.42));
        assert_eq!(perf.live_value(score_lane_addr), Some(0.75));
        assert_eq!(perf.live_value(score_song_addr), Some(0.18));
        assert_eq!(perf.live_value(removed_lane_addr), None);
    }

    #[test]
    fn needs_extension_detects_both_forward_horizon_and_rewind_below_base() {
        let project = Project::demo();
        let flags = LiveFlags::default();
        let mut perf = Performance::new(&project);
        perf.next_step = LIVE_RING_STEPS / 2 + 16;
        let win_mid = perf.compile(&project, &flags, None).unwrap();
        let mid_window = win_mid.live_window.expect("live window");
        assert!(mid_window.start >= LIVE_RING_STEPS / 2);
        assert!(mid_window.contains(perf.next_step));
        assert!(!perf.needs_extension());

        // Advancing past half the ring triggers forward extension.
        perf.next_step = mid_window.start + LIVE_RING_STEPS / 2;
        assert!(perf.needs_extension());

        // Rewinding behind `base` also triggers recompile so the ring covers `next_step`.
        perf.next_step = 0;
        assert!(perf.needs_extension());
        let win_rewound = perf.compile(&project, &flags, None).unwrap();
        let rewound_window = win_rewound.live_window.expect("live window");
        assert_eq!(rewound_window.start, 0);
        assert!(rewound_window.contains(0));
        assert!(!perf.needs_extension());
    }

    #[test]
    fn apply_rack_flags_updates_heard_and_queued_mixer_flags_without_landing_pending() {
        let project = Project::demo();
        let lane0 = project.lanes[0].id;
        let lane1 = project.lanes[1].id;
        let launch0 = project.lanes[0].launch[0];
        let r0 = project.racks[0].id;

        let mut initial_flags = LiveFlags::default();
        initial_flags.set_lane_muted(lane0, true);
        let mut perf = Performance::new_with_flags(&project, initial_flags);
        perf.playing = true;
        perf.next_step = 4;

        // Queue a bar-boundary lane launch, a section timeline remap, and a lane-mute flag change.
        perf.enqueue(
            16,
            Change::Launch {
                lane: lane0,
                entry: launch0,
            },
            "launch".into(),
        );
        let jump_seg = Segment::new(16, 64, None, project.end);
        perf.enqueue(
            16,
            Change::Timeline { segment: jump_seg },
            "jump section".into(),
        );
        let mut queued_flags = perf.heard_flags().clone();
        queued_flags.set_lane_muted(lane1, true);
        perf.enqueue(
            16,
            Change::Flags {
                flags: queued_flags.clone(),
            },
            "mute lane 1".into(),
        );

        let seq_before = perf.sequence;
        let mut rack_update = queued_flags.clone();
        rack_update.set_rack_muted(RackRef::Rack(r0), true).unwrap();
        rack_update.set_rack_muted(RackRef::Master, true).unwrap();
        perf.apply_rack_flags(&rack_update);

        assert_eq!(perf.sequence, seq_before + 1);
        // Rack mute/solo takes effect immediately on heard flags without leaking queued lane mutes.
        assert!(perf.heard_flags().rack_muted(RackRef::Rack(r0)));
        assert!(perf.heard_flags().rack_muted(RackRef::Master));
        assert!(perf.heard_flags().lane_muted(lane0));
        assert!(
            !perf.heard_flags().lane_muted(lane1),
            "pending lane mute must not leak early onto heard flags"
        );
        // Pending launch, timeline remap, and lane flags remain queued untouched.
        assert_eq!(perf.pending.len(), 3);
        assert!(perf.active().is_empty());
        assert_eq!(perf.heard_segment().song, 0);

        // Once transport crosses step 16, pending changes land and keep the rack mutes intact.
        perf.next_step = 17;
        let landed = perf.land_due();
        assert_eq!(landed.len(), 3);
        assert!(perf.pending.is_empty());
        assert_eq!(perf.active().len(), 1);
        assert_eq!(perf.last_launch(lane0), Some(launch0));
        // The jump left the demo's four-bar Seed section.
        let landed_seg = Segment {
            leaves: Some(64),
            ..jump_seg
        };
        assert_eq!(perf.heard_segment(), landed_seg);
        assert!(perf.heard_flags().lane_muted(lane1));
        assert!(perf.heard_flags().rack_muted(RackRef::Rack(r0)));
        assert!(perf.heard_flags().rack_muted(RackRef::Master));
    }

    #[test]
    fn a_queued_jump_knows_how_long_the_passage_it_leaves_lasts() {
        use crate::material::{Section, SectionInstance};
        use crate::music::EndRule;

        // Two sections of 16 and 32 steps, then a bar outside both.
        let mut project = Project::empty();
        project.bars = crate::domain::BarCount::new(4).unwrap();
        project.sections = vec![Section::new(1, "A", 16), Section::new(2, "B", 32)];
        project.instances = vec![
            SectionInstance::new(3, 1, 0),
            SectionInstance::new(4, 2, 16),
        ];
        let from = |heard: Segment, at: u64| {
            let mut perf = Performance::new(&project);
            perf.playing = true;
            perf.next_step = at;
            perf.set_segment(heard);
            assert_eq!(perf.heard_segment().leaves, None, "a cue");
            let segment = Segment::new(at, 0, None, EndRule::Loop);
            perf.enqueue(at, Change::Timeline { segment }, "jump".into());
            perf.pending_timeline().unwrap().1.leaves
        };
        let song = Segment::new(0, 0, None, EndRule::Continue);
        assert_eq!(from(song, 8), Some(16), "inside A");
        assert_eq!(from(song, 16), Some(16), "at the end of A");
        assert_eq!(from(song, 17), Some(32), "just inside B");
        assert_eq!(from(song, 56), Some(64), "outside both, in the song");
        assert_eq!(from(song, 72), None, "past the song's end");

        let looping = Segment::new(0, 0, Some((16, 8)), EndRule::Loop);
        assert_eq!(from(looping, 12), Some(16), "on the way in to a loop");
        assert_eq!(from(looping, 40), Some(8), "inside the loop");
    }

    #[test]
    fn land_all_clamps_segment_from_and_update_heard_project_syncs_pending_end_rule() {
        use crate::music::EndRule;

        let project = Project::demo();
        let mut perf = Performance::new(&project);
        perf.playing = true;
        perf.next_step = 4;

        let seg = Segment::new(32, 0, None, EndRule::Loop);
        perf.enqueue(32, Change::Timeline { segment: seg }, "jump".into());

        // Updating heard project with a new EndRule propagates to pending Timeline changes.
        let mut updated = project.clone();
        updated.end = EndRule::Stop;
        perf.update_heard_project(&updated, &LiveFlags::default());
        assert_eq!(perf.heard_segment().end, EndRule::Stop);
        assert!(matches!(
            perf.pending[0].change,
            Change::Timeline { segment } if segment.end == EndRule::Stop
        ));

        // Landing all early clamps segment.from to perf.next_step so segment.from <= next_step holds.
        perf.land_all();
        assert_eq!(perf.heard_segment().from, 4);
        assert_eq!(perf.heard_segment().end, EndRule::Stop);
    }
}
