//! Schedule a musical gesture as a single change to the audible window.
use super::{staging, LiveSession, MixFlag, SwitchIntent};
use crate::{document::PreparedFlags, sections::PlacedSection, Document, StageChoice, Transport};
use anyhow::{Context, Result};
use cadence_core::live::{Change, Landed, Performance, StagedChange};
use cadence_core::material::{Boundary, Id, Launchable, LiveFlags, Project};
use cadence_core::mixer::RackRef;
use cadence_core::timeline::Segment;

/// The session reports musical effects to the facade. Only a published
/// window calls for an audio update.
pub(crate) enum LiveUpdate {
    Notice(String),
    Scheduled {
        label: String,
        id: Option<u64>,
    },
    Fired {
        at: u64,
        moved_to: Option<u32>,
        stopped_solo: bool,
    },
}

pub(crate) enum SectionRequest {
    Staged(LiveUpdate),
    Jump(PlacedSection),
}

/// The fire boundary belongs to the transport. A simultaneous jump puts the
/// lane gestures on the destination visit, even across a loop or solo audition.
struct StagePlan {
    at: u64,
    jump: Option<PlacedSection>,
    restored: Option<(Performance, Transport)>,
}

/// One immutable landing shared by every marker in a Score frame.
pub struct StagedLanding<'a> {
    session: &'a LiveSession,
    pub song_step: u64,
    pub(crate) instance: Option<Id>,
}

impl StagedLanding<'_> {
    pub fn on_lane(&self, lane: Id) -> Option<(u64, Option<Id>)> {
        let node = match self.session.stage().staged_gate(lane)? {
            StagedChange::Launch { entry, .. } => Some(entry.node),
            StagedChange::Release { .. } => None,
            _ => return None,
        };
        Some((self.song_step, node))
    }
}

/// All queued gestures in a batch use one transport boundary. Authored edits
/// and live rides have separate entry points and cannot be enqueued here.
struct LiveBatch {
    at: u64,
    flags: Option<(LiveFlags, String)>,
    changes: Vec<(Change, String)>,
}

impl LiveBatch {
    fn at(at: u64) -> Self {
        Self {
            at,
            flags: None,
            changes: Vec::new(),
        }
    }

    fn gate(&mut self, lane: Id, entry: Option<Launchable>, label: String) {
        let change = match entry {
            Some(entry) => Change::Launch { lane, entry },
            None => Change::Release { lane },
        };
        self.changes.push((change, label));
    }

    fn jump(&mut self, mut segment: Segment, label: String) {
        segment.from = self.at;
        self.changes.push((Change::Timeline { segment }, label));
    }
}

pub(super) struct PreparedMix {
    playback: super::PreparedPlayback,
    flags: Option<PreparedFlags>,
}

fn launch_label(project: &Project, lane: Id, node: Id) -> String {
    format!(
        "{} ▶ {}",
        project.lane(lane).map_or("?", |lane| lane.name.as_str()),
        project
            .node(node)
            .map_or_else(|| "?".to_owned(), |node| node.display_name())
    )
}

fn release_label(project: &Project, lane: Id) -> String {
    format!(
        "{} ■",
        project.lane(lane).map_or("?", |lane| lane.name.as_str())
    )
}

impl LiveSession {
    pub(crate) fn launch_label(&self, project: &Project, lane: Id, node: Id) -> String {
        launch_label(project, lane, node)
    }

    pub(crate) fn lane_switch(
        &mut self,
        doc: &mut Document,
        lane: Id,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<LiveUpdate> {
        let value = intent.resolve(|| self.staging.effective_lane_flag(doc, lane, flag));
        if let Some(update) = self
            .staging
            .collect(doc.project(), flag.change(lane, value))?
        {
            return Ok(update);
        }
        let name = &doc.project().lane(lane).context("Lane missing")?.name;
        let label = format!("{name} {}", flag.label(value));
        let mut next = doc.flags().clone();
        flag.set(&mut next, lane, value);
        self.set_flags(doc, next, label)
    }

    pub(crate) fn clear_lane_flag(
        &mut self,
        doc: &mut Document,
        flag: MixFlag,
    ) -> Result<LiveUpdate> {
        let label = match flag {
            MixFlag::Mute => "Unmuted every lane",
            MixFlag::Solo => "Cleared every solo",
        };
        if self.staging.clear_flags(doc, flag) {
            return Ok(LiveUpdate::Notice(format!("Staged · {label}")));
        }
        let mut next = doc.flags().clone();
        for lane in &doc.project().lanes {
            flag.set(&mut next, lane.id, false);
        }
        self.set_flags(doc, next, label.into())
    }

    pub(crate) fn rack_switch(
        &mut self,
        doc: &mut Document,
        rack: RackRef,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<LiveUpdate> {
        let name = doc.project().rack_name(rack).context("Rack missing")?;
        let value = intent.resolve(|| flag.get_rack(doc.flags(), rack));
        let label = format!("Rack {name} {}", flag.label(value));
        let mut next = doc.flags().clone();
        if let Err(error) = flag.set_rack(&mut next, rack, value) {
            return match intent {
                SwitchIntent::Toggle => Ok(LiveUpdate::Notice(error.to_string())),
                SwitchIntent::Set(_) => Err(error),
            };
        }
        self.set_flags(doc, next, label)
    }

    fn set_flags(
        &mut self,
        doc: &mut Document,
        next: LiveFlags,
        label: String,
    ) -> Result<LiveUpdate> {
        if doc.flags() == &next {
            return Ok(LiveUpdate::Notice(label));
        }
        // Rack switches are immediate even when lane gestures are quantized.
        let at = if doc.flags().mixer_compatible(&next) {
            self.perf
                .boundary(doc.project(), doc.project().timing.launch)?
        } else {
            self.perf.next_step
        };
        let mut batch = LiveBatch::at(at);
        batch.flags = Some((next, label.clone()));
        self.schedule(doc, batch, label)
    }

    pub(crate) fn gate(
        &mut self,
        doc: &mut Document,
        lane: Id,
        entry: Option<Launchable>,
        at: Option<Boundary>,
    ) -> Result<LiveUpdate> {
        let gesture = match entry {
            Some(entry) => StagedChange::Launch { lane, entry },
            None => StagedChange::Release { lane },
        };
        let project = doc.project();
        if let Some(update) = self.staging.collect(project, gesture)? {
            return Ok(update);
        }
        let label = match entry {
            Some(entry) => launch_label(project, lane, entry.node),
            None if self.perf.lane_state(lane).is_none()
                && self.perf.pending_for_lane(lane).next().is_none() =>
            {
                return Ok(LiveUpdate::Notice(format!(
                    "{} has no override",
                    project.lane(lane).context("Lane missing")?.name
                )));
            }
            None => release_label(project, lane),
        };
        let mut batch = LiveBatch::at(
            self.perf
                .boundary(project, at.unwrap_or(project.timing.launch))?,
        );
        batch.gate(lane, entry, label.clone());
        self.schedule(doc, batch, label)
    }

    pub(crate) fn toggle_lane(
        &mut self,
        doc: &mut Document,
        lane: Id,
        at: Option<Boundary>,
    ) -> Result<LiveUpdate> {
        let source = doc.project().lane(lane).context("Lane missing")?;
        let playing = self.staging.staged_gate(lane).map_or_else(
            || self.perf.expected().iter().any(|entry| entry.lane == lane),
            |gesture| matches!(gesture, StagedChange::Launch { .. }),
        );
        let entry = if playing {
            None
        } else {
            Some(
                self.perf
                    .last_launch(lane)
                    .filter(|e| doc.project().node(e.node).is_some())
                    .or_else(|| source.launch.first().copied())
                    .context("This lane has no launch slots · add one in the Launchpad")?,
            )
        };
        self.gate(doc, lane, entry, at)
    }

    pub(crate) fn release_all(
        &mut self,
        doc: &mut Document,
        at: Option<Boundary>,
    ) -> Result<LiveUpdate> {
        let project = doc.project();
        let empty = || LiveUpdate::Notice("No overrides active".into());
        if self.staging.is_active() {
            let mut last = None;
            for lane in &project.lanes {
                let lane = lane.id;
                if self.perf.lane_state(lane).is_some()
                    || self
                        .perf
                        .pending_for_lane(lane)
                        .any(|p| matches!(p.change, Change::Launch { .. }))
                    || self.staging.staged_launch(lane).is_some()
                {
                    last = self
                        .staging
                        .collect(project, StagedChange::Release { lane })?;
                }
            }
            return Ok(last.unwrap_or_else(empty));
        }
        if !self.perf.overriding()
            && !self
                .perf
                .pending()
                .iter()
                .any(|p| matches!(p.change, Change::Launch { .. } | Change::Release { .. }))
        {
            return Ok(empty());
        }
        let mut batch = LiveBatch::at(
            self.perf
                .boundary(project, at.unwrap_or(project.timing.launch))?,
        );
        batch
            .changes
            .push((Change::ReleaseAll, "release all".into()));
        self.schedule(doc, batch, "Release all".into())
    }

    pub(crate) fn next_instance_of(
        &self,
        project: &Project,
        id: Id,
        cursor: u32,
    ) -> Option<PlacedSection> {
        Self::next_section(&self.perf, project, id, cursor)
    }

    fn next_section(
        perf: &Performance,
        project: &Project,
        id: Id,
        cursor: u32,
    ) -> Option<PlacedSection> {
        let section = project.section(id)?;
        let position = if perf.playing {
            perf.timeline()
                .song_step(perf.next_step, project.arrangement_steps().max(1) as u64)
        } else {
            None
        }
        .unwrap_or(u64::from(cursor));
        let instance = project
            .instances
            .iter()
            .filter(|i| i.section == id)
            .min_by_key(|i| (u64::from(i.start_step) <= position, i.start_step))?;
        Some(PlacedSection::from((instance, section)))
    }

    pub(crate) fn request_section(
        &mut self,
        project: &Project,
        section: Id,
        cursor: u32,
    ) -> Result<SectionRequest> {
        if let Some(update) = self
            .staging
            .collect(project, StagedChange::JumpSection { section })?
        {
            return Ok(SectionRequest::Staged(update));
        }
        Ok(SectionRequest::Jump(
            self.next_instance_of(project, section, cursor)
                .context("Section missing")?,
        ))
    }

    fn schedule(
        &mut self,
        doc: &mut Document,
        batch: LiveBatch,
        label: String,
    ) -> Result<LiveUpdate> {
        let id = self.apply_batch(doc, batch, self.perf.clone())?;
        Ok(LiveUpdate::Scheduled { label, id })
    }

    /// Static flags and the live score become visible together.
    fn apply_batch(
        &mut self,
        doc: &mut Document,
        batch: LiveBatch,
        mut performance: Performance,
    ) -> Result<Option<u64>> {
        let mut landed = Vec::new();
        let mut last = None;
        let flags = if let Some((flags, label)) = batch.flags {
            let prepared = doc.prepare_flags(flags)?;
            if let Some(next) = &prepared {
                let flags = next.flags();
                if !doc.flags().mixer_compatible(flags) {
                    performance.apply_rack_flags(flags);
                    landed.push(Landed {
                        at: performance.next_step,
                        change: Change::Flags {
                            flags: performance.heard_flags().clone(),
                        },
                        label: label.clone(),
                    });
                }
                if doc.flags().muted_lanes != flags.muted_lanes
                    || doc.flags().solo_lanes != flags.solo_lanes
                {
                    last = Some(performance.enqueue(
                        batch.at,
                        Change::Flags {
                            flags: flags.clone(),
                        },
                        label,
                    ));
                }
            }
            prepared
        } else {
            None
        };
        for (change, label) in batch.changes {
            last = Some(performance.enqueue(batch.at, change, label));
        }
        if last.is_some() {
            landed.extend(performance.land_due());
        }
        let mix = self.prepare_mix(doc, flags, performance, landed)?;
        self.publish_mix(doc, mix);
        Ok(last)
    }

    pub(crate) fn schedule_jump(
        &mut self,
        doc: &mut Document,
        segment: Segment,
        label: String,
    ) -> Result<Option<u64>> {
        let mut batch = LiveBatch::at(segment.from);
        batch.jump(segment, label);
        self.apply_batch(doc, batch, self.perf.clone())
    }
    pub(crate) fn cancel_pending(
        &mut self,
        doc: &mut Document,
        all: bool,
    ) -> Result<Option<Vec<String>>> {
        let mut pending: Vec<_> = self
            .perf
            .pending()
            .iter()
            .rev()
            .filter(|p| !matches!(p.change, Change::Song { .. }))
            .take(if all { usize::MAX } else { 1 })
            .collect();
        if pending.is_empty() {
            return Ok(None);
        }
        pending.reverse();
        let had_flags = pending
            .iter()
            .any(|p| matches!(p.change, Change::Flags { .. }));
        let labels = pending.iter().map(|p| p.label.clone()).collect();
        let ids: Vec<_> = pending.iter().map(|p| p.id).collect();
        let mut performance = self.perf.clone();
        performance.remove_pending(&ids);
        let flags = if had_flags {
            Self::pending_flags(&performance)
                .map_or_else(|| performance.heard_flags(), |(_, flags)| flags)
        } else {
            doc.flags()
        };
        let flags = doc.prepare_flags(flags.clone())?;
        let mix = self.prepare_mix(doc, flags, performance, Vec::new())?;
        self.publish_mix(doc, mix);
        Ok(Some(labels))
    }

    fn pending_flags(performance: &Performance) -> Option<(u64, &LiveFlags)> {
        // Flag changes retain insertion order and never overtake one another.
        performance
            .pending()
            .iter()
            .rev()
            .find_map(|p| match &p.change {
                Change::Flags { flags } => Some((p.at, flags)),
                _ => None,
            })
    }

    pub(super) fn prepare_mix(
        &self,
        doc: &Document,
        flags: Option<PreparedFlags>,
        performance: Performance,
        landed: Vec<Landed>,
    ) -> Result<PreparedMix> {
        let effective = flags.as_ref().map_or(doc.flags(), PreparedFlags::flags);
        let playback = self.prepare_playback(
            doc.filter_grooves_bank(),
            doc.project(),
            effective,
            performance,
            landed,
        )?;
        Ok(PreparedMix { flags, playback })
    }

    pub(super) fn publish_mix(&mut self, doc: &mut Document, mix: PreparedMix) {
        if let Some(flags) = mix.flags {
            doc.install_flags(flags);
        }
        self.publish(mix.playback);
    }
}

impl LiveSession {
    /// Pending lane flags cannot overtake an earlier flag snapshot. All
    /// sibling gestures in the reviewed group must wait for the same step.
    fn fire_step(perf: &Performance, project: &Project, changes: &[StagedChange]) -> Result<u64> {
        let at = perf.boundary(project, project.timing.launch)?;
        if changes
            .iter()
            .any(|c| matches!(c, StagedChange::Mute { .. } | StagedChange::Solo { .. }))
        {
            return Ok(Self::pending_flags(perf).map_or(at, |(step, _)| step.max(at)));
        }
        Ok(at)
    }

    fn stage_plan(
        &self,
        project: &Project,
        cursor: u32,
        changes: &[StagedChange],
    ) -> Result<StagePlan> {
        let section = self.staging.staged_section();
        let restored = self
            .perf
            .audition
            .filter(|audition| audition.solo && section.is_some())
            .map(|audition| self.without_audition(audition));
        let performance = restored
            .as_ref()
            .map_or(&self.perf, |(performance, _)| performance);
        let at = Self::fire_step(performance, project, changes)?;
        let jump = section
            .map(|id| {
                Self::next_section(performance, project, id, cursor)
                    .context("Staged section is no longer placed")
            })
            .transpose()?;
        Ok(StagePlan { at, jump, restored })
    }

    pub(crate) fn song_position(&self, project: &Project, step: u64) -> u64 {
        let length = project.arrangement_steps().max(1) as u64;
        self.perf
            .timeline()
            .song_step(step, length)
            .unwrap_or(length - 1)
    }

    pub(crate) fn staged_landing(
        &self,
        project: &Project,
        cursor: u32,
    ) -> Option<StagedLanding<'_>> {
        let plan = self
            .stage_plan(project, cursor, self.staging.changes()?)
            .ok()?;
        let (song_step, instance) = match plan.jump {
            Some(section) => (u64::from(section.start_step), Some(section.instance)),
            None => (self.song_position(project, plan.at), None),
        };
        Some(StagedLanding {
            session: self,
            song_step,
            instance,
        })
    }

    pub(crate) fn fire_from_jam(
        &mut self,
        doc: &mut Document,
        cursor: u32,
    ) -> Result<Option<LiveUpdate>> {
        match self.staging.changes() {
            None => Ok(None),
            Some([]) => {
                self.staging.discard();
                Ok(Some(LiveUpdate::Notice("Exited staging".into())))
            }
            Some(_) => self
                .finish_staging(doc, StageChoice::Fire, cursor)
                .map(Some),
        }
    }

    pub(crate) fn finish_staging(
        &mut self,
        doc: &mut Document,
        choice: StageChoice,
        cursor: u32,
    ) -> Result<LiveUpdate> {
        let changes = self.staging.changes().context("Not staging")?;
        let result = match choice {
            StageChoice::Discard => {
                LiveUpdate::Notice(format!("Discarded {}", staging::summary(changes)))
            }
            StageChoice::Fire if changes.is_empty() => {
                LiveUpdate::Notice("Nothing was staged".into())
            }
            StageChoice::Fire => self.fire_staged(doc, cursor)?,
        };
        self.staging.discard();
        Ok(result)
    }

    fn fire_staged(&mut self, doc: &mut Document, cursor: u32) -> Result<LiveUpdate> {
        let project = doc.project();
        let changes = self.staging.for_fire(project)?;
        let StagePlan { at, jump, restored } = self.stage_plan(project, cursor, changes)?;
        let stopped_solo = restored.is_some();
        let (performance, mut transport) =
            restored.unwrap_or_else(|| (self.perf.clone(), self.transport));
        let mut batch = LiveBatch::at(at);
        let mut next = doc.flags().clone();
        let mut moved_to = None;
        for change in changes {
            match *change {
                StagedChange::Mute { lane, muted } => next.set_lane_muted(lane, muted),
                StagedChange::Solo { lane, solo } => next.set_lane_solo(lane, solo),
                StagedChange::Launch { lane, entry } => {
                    batch.gate(lane, Some(entry), launch_label(project, lane, entry.node))
                }
                StagedChange::Release { lane } => {
                    batch.gate(lane, None, release_label(project, lane))
                }
                StagedChange::JumpSection { .. } => {
                    let section = jump
                        .as_ref()
                        .context("Staged section is no longer placed")?;
                    let start = u64::from(section.start_step);
                    let looping = performance.heard_segment().region.is_some();
                    let region = looping.then_some((start, u64::from(section.length_steps)));
                    batch.jump(
                        Segment::new(at, start, region, project.end),
                        format!("section {}", section.name),
                    );
                    if looping {
                        transport.loop_region = Some(section.region());
                    }
                    if !performance.playing {
                        moved_to = Some(section.start_step);
                        transport.step = at;
                    }
                }
            }
        }
        batch.flags = Some((next, "staged change".into()));
        self.apply_batch(doc, batch, performance)?;
        self.transport = transport;
        Ok(LiveUpdate::Fired {
            at,
            moved_to,
            stopped_solo,
        })
    }
}
