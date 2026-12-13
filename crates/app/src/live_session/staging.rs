//! A stage is an ordered list of the latest gesture for each musical target.
//! Undo removes the most recently changed target, independent of the document.
use super::{LiveSession, LiveUpdate};
use crate::Document;
use anyhow::{ensure, Context, Result};
use cadence_core::live::StagedChange;
use cadence_core::material::{Id, Launchable, LiveFlags, Project};
use cadence_core::mixer::RackRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixFlag {
    Mute,
    Solo,
}

/// A toggle observes the latest effective switch, including an uncommitted
/// stage. Explicit assignments, including momentary press and release, do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchIntent {
    Toggle,
    Set(bool),
}

impl SwitchIntent {
    pub(crate) fn resolve(self, current: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Toggle => !current(),
            Self::Set(value) => value,
        }
    }
}

impl MixFlag {
    pub(super) fn get(self, flags: &LiveFlags, lane: Id) -> bool {
        match self {
            Self::Mute => flags.lane_muted(lane),
            Self::Solo => flags.lane_solo(lane),
        }
    }

    pub(super) fn set(self, flags: &mut LiveFlags, lane: Id, value: bool) {
        match self {
            Self::Mute => flags.set_lane_muted(lane, value),
            Self::Solo => flags.set_lane_solo(lane, value),
        }
    }

    pub(super) fn get_rack(self, flags: &LiveFlags, rack: RackRef) -> bool {
        match self {
            Self::Mute => flags.rack_muted(rack),
            Self::Solo => flags.rack_solo(rack),
        }
    }

    pub(super) fn set_rack(self, flags: &mut LiveFlags, rack: RackRef, value: bool) -> Result<()> {
        match self {
            Self::Mute => flags.set_rack_muted(rack, value),
            Self::Solo => flags.set_rack_solo(rack, value),
        }
    }

    pub(super) fn label(self, value: bool) -> &'static str {
        match (self, value) {
            (Self::Mute, true) => "muted",
            (Self::Mute, false) => "unmuted",
            (Self::Solo, true) => "soloed",
            (Self::Solo, false) => "unsoloed",
        }
    }

    pub(super) fn change(self, lane: Id, value: bool) -> StagedChange {
        match self {
            Self::Mute => StagedChange::Mute { lane, muted: value },
            Self::Solo => StagedChange::Solo { lane, solo: value },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Gate(Id),
    Flag(Id, MixFlag),
    Section,
}

fn target(change: &StagedChange) -> Target {
    match *change {
        StagedChange::Launch { lane, .. } | StagedChange::Release { lane } => Target::Gate(lane),
        StagedChange::Mute { lane, .. } => Target::Flag(lane, MixFlag::Mute),
        StagedChange::Solo { lane, .. } => Target::Flag(lane, MixFlag::Solo),
        StagedChange::JumpSection { .. } => Target::Section,
    }
}

/// Validate on collection and again when firing. A valid target can disappear
/// while other song edits are being performed.
fn validate(project: &Project, change: &StagedChange) -> Result<()> {
    match *change {
        StagedChange::JumpSection { section } => {
            let definition = project.section(section).context("Section missing")?;
            ensure!(
                project.instances.iter().any(|i| i.section == section),
                "Section '{}' is not placed on the song · place it via the Palette",
                definition.name
            );
        }
        StagedChange::Launch { lane, entry } => project.validate_launch(lane, entry)?,
        StagedChange::Release { lane }
        | StagedChange::Mute { lane, .. }
        | StagedChange::Solo { lane, .. } => {
            project.lane(lane).context("Lane missing")?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Staging {
    changes: Option<Vec<StagedChange>>,
}

pub(crate) enum Review {
    Notice(&'static str),
    Pending,
}

pub(super) fn summary(changes: &[StagedChange]) -> String {
    let count = changes.len();
    format!("{count} staged change{}", if count == 1 { "" } else { "s" })
}

impl Staging {
    pub(super) fn exit_empty(&mut self) -> Option<&'static str> {
        self.changes
            .take_if(|items| items.is_empty())
            .map(|_| "Exited staging")
    }

    pub(super) fn discard(&mut self) {
        self.changes = None;
    }

    pub(super) fn collect(
        &mut self,
        project: &Project,
        change: StagedChange,
    ) -> Result<Option<LiveUpdate>> {
        validate(project, &change)?;
        let Some(changes) = self.changes.as_mut() else {
            return Ok(None);
        };
        let slot = target(&change);
        let label = change.label(project);
        changes.retain(|old| target(old) != slot);
        changes.push(change);
        let count = changes.len();
        Ok(Some(LiveUpdate::Notice(format!(
            "Staged {label} · {count} change{} ready to fire",
            if count == 1 { "" } else { "s" }
        ))))
    }

    pub(super) fn for_fire(&self, project: &Project) -> Result<&[StagedChange]> {
        let changes = self.changes.as_deref().context("Not staging")?;
        for change in changes {
            validate(project, change)?;
        }
        Ok(changes)
    }

    /// Remove staged ON gestures as well as clearing any existing switches.
    /// Leave unrelated gestures in their original undo order.
    pub(super) fn clear_flags(&mut self, doc: &Document, flag: MixFlag) -> bool {
        let Some(changes) = self.changes.as_mut() else {
            return false;
        };
        changes.retain(|change| !matches!(target(change), Target::Flag(_, old) if old == flag));
        changes.extend(
            doc.project()
                .lanes
                .iter()
                .filter(|lane| flag.get(doc.flags(), lane.id))
                .map(|lane| flag.change(lane.id, false)),
        );
        true
    }

    fn for_target(&self, slot: Target) -> Option<&StagedChange> {
        self.changes
            .as_ref()?
            .iter()
            .find(|change| target(change) == slot)
    }
}

impl Staging {
    pub fn is_active(&self) -> bool {
        self.changes.is_some()
    }

    pub fn changes(&self) -> Option<&[StagedChange]> {
        self.changes.as_deref()
    }

    pub fn summary(&self) -> Option<String> {
        self.changes().map(summary)
    }

    pub(crate) fn staged_flag(&self, lane: Id, flag: MixFlag) -> Option<bool> {
        match *self.for_target(Target::Flag(lane, flag))? {
            StagedChange::Mute { muted, .. } => Some(muted),
            StagedChange::Solo { solo, .. } => Some(solo),
            _ => None,
        }
    }

    pub(crate) fn effective_lane_flag(&self, doc: &Document, lane: Id, flag: MixFlag) -> bool {
        self.staged_flag(lane, flag)
            .unwrap_or_else(|| flag.get(doc.flags(), lane))
    }

    pub(super) fn staged_gate(&self, lane: Id) -> Option<&StagedChange> {
        self.for_target(Target::Gate(lane))
    }

    pub fn staged_section(&self) -> Option<Id> {
        match *self.for_target(Target::Section)? {
            StagedChange::JumpSection { section } => Some(section),
            _ => None,
        }
    }

    pub(crate) fn staged_launch(&self, lane: Id) -> Option<Launchable> {
        match *self.staged_gate(lane)? {
            StagedChange::Launch { entry, .. } => Some(entry),
            _ => None,
        }
    }

    pub(crate) fn staged_release(&self, lane: Id) -> bool {
        matches!(self.staged_gate(lane), Some(StagedChange::Release { .. }))
    }
}

impl LiveSession {
    pub(crate) fn stage(&self) -> &Staging {
        &self.staging
    }

    pub(crate) fn start_staging(&mut self) -> Result<()> {
        ensure!(
            !self.staging.is_active(),
            "Already staging · fire or discard the staged changes first"
        );
        self.staging.changes = Some(Vec::new());
        Ok(())
    }

    pub(crate) fn review_staging(&mut self) -> Result<Review> {
        if !self.staging.is_active() {
            self.start_staging()?;
            return Ok(Review::Notice("Staging live changes"));
        }
        Ok(self
            .staging
            .exit_empty()
            .map_or(Review::Pending, Review::Notice))
    }

    pub(crate) fn pop_staged(&mut self) -> Option<(StagedChange, usize)> {
        let changes = self.staging.changes.as_mut()?;
        Some((changes.pop()?, changes.len()))
    }
}
