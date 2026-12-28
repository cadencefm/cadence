//! Musical transactions within one open document. Each edge carries the
//! lifetimes it retired in either direction. Live flags and save destinations
//! belong to the document and never travel with a musical edit.
use super::{CoalesceKey, HistoryStep, Identities, Project, Retirement, Selection};
use anyhow::{Context, Result};
use cadence_core::assets::SampleRelocation;

const HISTORY_LIMIT: usize = 128;

struct Entry {
    project: Project,
    selection: Option<Selection>,
    retired: Vec<Retirement>,
    recovery: bool,
}

#[derive(Default)]
pub(super) struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    gesture: Option<CoalesceKey>,
    /// Outlives the recovery's own entry, which later edits can push past the limit.
    contains_recovery: bool,
}

impl History {
    pub(super) fn contains_recovery(&self) -> bool {
        self.contains_recovery
    }

    pub(super) fn can_extend(&self) -> bool {
        !self.undo.is_empty() && self.redo.is_empty()
    }

    pub(super) fn break_coalesce(&mut self) {
        self.gesture = None;
    }

    pub(super) fn record(
        &mut self,
        project: &Project,
        selection: Option<Selection>,
        gesture: Option<(CoalesceKey, bool)>,
    ) {
        let reuse = gesture.is_some_and(|(key, continuing)| {
            continuing && self.gesture == Some(key) && self.can_extend()
        });
        self.gesture = gesture.map(|(key, _)| key);
        if reuse {
            return;
        }
        if self.undo.len() >= HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(Entry {
            project: project.clone(),
            selection,
            retired: Vec::new(),
            recovery: false,
        });
        self.redo.clear();
    }

    pub(super) fn record_recovery(&mut self, project: &Project) {
        self.record(project, None, None);
        if let Some(entry) = self.undo.last_mut() {
            entry.recovery = true;
        }
        self.contains_recovery = true;
    }

    pub(super) fn retire(&mut self, retired: Vec<Retirement>) {
        if let Some(entry) = self.undo.last_mut() {
            entry.retired.extend(retired);
        }
    }

    pub(super) fn include_samples(
        &self,
        paths: &mut SampleRelocation,
        resolve: impl Fn(&str) -> Option<String>,
    ) {
        for entry in self.undo.iter().chain(&self.redo) {
            paths.include(&entry.project, |_, locator| resolve(locator));
        }
    }

    pub(super) fn relocate_samples(&mut self, paths: &SampleRelocation) {
        for entry in self.undo.iter_mut().chain(&mut self.redo) {
            paths.apply_to_project(&mut entry.project);
        }
    }

    pub(super) fn peek(&self, step: HistoryStep) -> Option<&Project> {
        match step {
            HistoryStep::Undo => self.undo.last(),
            HistoryStep::Redo => self.redo.last(),
        }
        .map(|entry| &entry.project)
    }

    pub(super) fn step(
        &mut self,
        step: HistoryStep,
        project: &mut Project,
        identities: &mut Identities,
        selection: Selection,
    ) -> Result<Option<Selection>> {
        let (from, to) = match step {
            HistoryStep::Undo => (&mut self.undo, &mut self.redo),
            HistoryStep::Redo => (&mut self.redo, &mut self.undo),
        };
        let mut entry = from.pop().context("History entry missing")?;
        self.gesture = None;
        if entry.recovery {
            self.contains_recovery = step == HistoryStep::Redo;
        }
        identities.observe(&entry.project, &entry.retired);
        std::mem::swap(&mut entry.project, project);
        let restored = entry.selection.replace(selection);
        to.push(entry);
        Ok(restored)
    }
}
