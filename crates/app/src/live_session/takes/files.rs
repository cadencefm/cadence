//! Take file destinations and permission to replace the displayed performance.
use super::{LiveSession, TakeSession};
use crate::perform::TakeDestination;
use crate::{Document, HostIo};
use anyhow::{ensure, Result};
use cadence_core::store::WriteMode;
use cadence_core::take::Take;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
enum Change {
    Load(PathBuf),
    Discard,
}

/// Permission is specific to the displayed performance. A growing recording
/// must be reviewed again if additional musical changes have landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TakeStamp {
    generation: u64,
    events: Option<usize>,
}

impl TakeSession {
    pub(crate) fn stamp(&self) -> TakeStamp {
        TakeStamp {
            generation: self.generation(),
            events: self.event_count(),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct PendingTake {
    stamp: TakeStamp,
    change: Change,
}

impl PendingTake {
    pub(crate) fn loading(&self) -> bool {
        self.load_path().is_some()
    }

    fn new(takes: &TakeSession, change: Change) -> Self {
        Self {
            stamp: takes.stamp(),
            change,
        }
    }

    pub(crate) fn discard(takes: &TakeSession) -> Self {
        Self::new(takes, Change::Discard)
    }

    pub(crate) fn load(takes: &TakeSession, path: PathBuf) -> Self {
        Self::new(takes, Change::Load(path))
    }

    pub(crate) fn load_path(&self) -> Option<&Path> {
        match &self.change {
            Change::Load(path) => Some(path),
            Change::Discard => None,
        }
    }

    pub(crate) fn prompt(&self) -> String {
        if self.loading() {
            return "Save or discard the current take before loading another".into();
        }
        let count = self.stamp.events.unwrap_or_default();
        format!(
            "Discard unsaved take ({count} event{})?",
            if count == 1 { "" } else { "s" }
        )
    }

    pub(crate) fn check(&self, takes: &TakeSession) -> Result<()> {
        ensure!(
            self.stamp == takes.stamp(),
            "Take changed. Review the current performance again."
        );
        Ok(())
    }
}

impl LiveSession {
    pub(crate) fn publish_take(
        &mut self,
        io: &dyn HostIo,
        doc: &Document,
        destination: TakeDestination,
    ) -> Result<(PathBuf, usize)> {
        // Expanding a short name under takes/ never grants permission to overwrite it.
        let expand = |path: PathBuf, mode| {
            if path.components().count() == 1 && !path.to_string_lossy().ends_with(".jsonl") {
                let name = format!("{}.take.jsonl", path.display());
                (
                    doc.asset_base().join("takes").join(name),
                    WriteMode::CreateNew,
                )
            } else {
                (path, mode)
            }
        };
        let (path, authority) = match destination {
            TakeDestination::Proposed(path) => expand(path, WriteMode::CreateNew),
            TakeDestination::Explicit(path) => expand(path.into_path(), WriteMode::Replace),
            TakeDestination::Chosen(path) => (path.into_path(), WriteMode::Replace),
        };
        let target = io.resolve_output_path(&path, doc.current_save_path())?;
        let mode = if io.exists(&target) {
            authority
        } else {
            WriteMode::CreateNew
        };
        let take = self.takes.save(io, &target, mode, self.perf.next_step)?;
        Ok((target, take.events.len()))
    }

    pub(crate) fn discard_take(&mut self, io: &dyn HostIo) -> bool {
        self.takes.discard(io, self.perf.playing)
    }

    pub(crate) fn load_take(&mut self, take: Take, path: PathBuf) {
        self.takes.load(take, Some(path));
    }
}
