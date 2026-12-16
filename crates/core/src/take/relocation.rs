//! Sample references in a recorded performance belong to the header and
//! every subsequent song change, including patches no longer in the song.
use super::{Take, TakeChange, TakeJournal, TakeJournalSink};
use crate::assets::SampleRelocation;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

impl Take {
    /// Translate each recorded locator once, retaining the exact event order
    /// and musical boundaries. The original file remains a separate artifact.
    pub fn relocate_samples(
        &mut self,
        paths: &mut SampleRelocation,
        resolve: &impl Fn(&str) -> Option<String>,
    ) -> bool {
        let mut changed = paths.for_project(&mut self.header.project, resolve);
        for event in &mut self.events {
            changed |= match &mut event.change {
                TakeChange::Edits { edits } => paths.for_edits(edits, resolve),
                TakeChange::Replace { project } => paths.for_project(project, resolve),
                TakeChange::Launch { .. }
                | TakeChange::Release { .. }
                | TakeChange::ReleaseAll
                | TakeChange::Flags { .. }
                | TakeChange::LiveValue { .. }
                | TakeChange::Segment { .. } => false,
            };
        }
        changed
    }
}

/// A fresh stream with the same elapsed performance as the original.
/// Until publication, abandoning the save discards only the new stream.
pub struct PreparedJournal(Option<TakeJournal>);

impl Drop for PreparedJournal {
    fn drop(&mut self) {
        if let Some(sink) = self.0.take().and_then(|journal| journal.sink) {
            let _ = sink.discard();
        }
    }
}

impl PreparedJournal {
    /// Continue at the new destination. Close the old journal at the
    /// handoff so its original sample paths remain usable with the old song.
    pub fn publish(mut self, active: &mut TakeJournal) {
        if let Some(next) = self.0.take() {
            let prior = std::mem::replace(active, next);
            // The live journal already holds the entire performance, even
            // if the previous background writer was unable to finish.
            let _ = prior.seal(active.end_step);
        }
    }
}

impl TakeJournal {
    /// Stage the complete recording before changing the project's directory.
    /// The caller opens an exclusive sibling only for a stream that moves.
    pub fn prepare_relocation(
        &self,
        paths: &mut SampleRelocation,
        resolve: &impl Fn(&str) -> Option<String>,
        open: impl FnOnce(&Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)>,
    ) -> Result<Option<PreparedJournal>> {
        let mut take = self.snapshot(self.end_step);
        if !take.relocate_samples(paths, resolve) {
            return Ok(None);
        }
        let (path, sink) = if self.sink.is_some() {
            let original = self
                .path
                .as_deref()
                .context("Recording has no journal path")?;
            let (path, mut writer) = open(original)?;
            let accepted = writer.write_header(&take.header)
                && take.events.iter().all(|event| writer.write_event(event))
                && (self.end_step == self.start_step() || writer.write_mark(self.end_step))
                && !writer.is_capped();
            if !accepted {
                writer
                    .discard()
                    .context("Discarding incomplete take journal")?;
                anyhow::bail!("Relocated recording exceeds take journal capacity");
            }
            (Some(path), Some(writer))
        } else {
            (None, None)
        };
        Ok(Some(PreparedJournal(Some(Self {
            path,
            header: take.header,
            events: take.events,
            end_step: self.end_step,
            last_mark_bar: self.last_mark_bar,
            capped: self.is_capped(),
            sink,
        }))))
    }
}
