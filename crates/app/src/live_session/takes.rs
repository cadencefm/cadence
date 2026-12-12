//! Take journals, selection and the lifetime of a rolling performance.
use super::{LiveSession, TakeSession};
use crate::{overrides::GrowingKeeps, Document, HostIo};
use anyhow::Result;
use cadence_core::live::Landed;
use cadence_core::take::Take;
use std::path::PathBuf;

impl LiveSession {
    pub(crate) fn takes(&self) -> &TakeSession {
        &self.takes
    }
    pub(crate) fn arm_take(&mut self, armed: bool) {
        self.takes.armed = armed;
    }
    pub(crate) fn set_takes_dir(&mut self, dir: PathBuf) {
        self.takes.session_dir = Some(dir);
    }
    pub(crate) fn mark_take_saved(&mut self) {
        self.takes.saved = true;
    }

    pub(super) fn record_changes(&mut self, landed: &[Landed]) {
        if landed.is_empty() {
            return;
        }
        if let Some(take) = self.takes.active.as_mut() {
            take.record(landed);
            self.takes.saved = false;
        }
    }

    pub(crate) fn advance_take(&mut self, next_step: u64) {
        if let Some(take) = self.takes.active.as_mut() {
            take.advance_to(next_step);
        }
    }

    pub(crate) fn finish_take(&mut self, io: &dyn HostIo) -> Result<()> {
        if let Some(mut journal) = self.takes.take_active() {
            let path = journal.path.clone();
            let landed = self.perf.land_due();
            journal.record(&landed);
            if let Some(sealed) = journal.seal(self.perf.next_step)? {
                self.takes.set_last(Some(sealed));
                self.takes.last_sealed_path = path;
                if let Some(dir) = &self.takes.session_dir {
                    let _ = io.prune_takes_dir(dir, cadence_core::store::DEFAULT_UNKEPT_TAKES);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn discard_take(&mut self, io: &dyn HostIo) -> bool {
        let active_journal = self.takes.take_active();
        let had_active = active_journal.is_some();
        let active_path = active_journal.as_ref().and_then(|t| t.path.clone());
        drop(active_journal);
        let had_last = self.takes.take_last().is_some();
        let sealed_path = self.takes.last_sealed_path.take();
        let was_saved = self.takes.saved;
        if let Some(dir) = &self.takes.session_dir {
            if let Some(path) = active_path.as_deref() {
                if path.starts_with(dir) {
                    let _ = io.remove_file(path);
                }
            }
            if !was_saved {
                if let Some(path) = sealed_path.as_deref() {
                    if path.starts_with(dir) {
                        let _ = io.remove_file(path);
                    }
                }
            }
        }
        self.takes.cursor_bar = 0;
        self.takes.clear_marks();
        self.takes.saved = false;
        if had_active && self.perf.playing {
            self.takes.armed = false;
        }
        had_active || had_last
    }

    pub(crate) fn open_take(&mut self, io: &dyn HostIo) -> Result<()> {
        if !self.takes.armed || self.takes.active.is_some() {
            return Ok(());
        }
        let start = self.perf.next_step;
        let (path, sink) = match &self.takes.session_dir {
            Some(dir) => {
                let p = io.next_session_take_path(dir)?;
                let s = io.open_take_sink(&p)?;
                (Some(p), Some(s))
            }
            None => (None, None),
        };
        self.takes
            .set_active(Some(cadence_core::take::TakeJournal::open_with_sink(
                path,
                sink,
                self.perf.heard(),
                self.perf.heard_flags(),
                self.perf.active(),
                start,
                Some(self.perf.heard_segment()),
            )?));
        self.takes.saved = false;
        Ok(())
    }

    pub(crate) fn load_take(&mut self, take: Take, path: Option<PathBuf>) {
        self.takes.set_last(Some(take));
        self.takes.last_sealed_path = path;
        self.takes.cursor_bar = 0;
        self.takes.clear_marks();
        self.takes.saved = true;
    }

    pub(crate) fn select_take_range(
        &mut self,
        start: usize,
        end: usize,
        total: usize,
    ) -> Option<(usize, usize)> {
        self.takes.select_range(start, end, total)
    }

    pub(crate) fn select_take_bar(&mut self, bar: usize, extend: bool, total: usize) {
        self.takes.select_bar(bar, extend, total);
    }

    pub(crate) fn clear_take_marks(&mut self) {
        self.takes.clear_marks();
    }
    pub(crate) fn finish_take_selection(&mut self) {
        self.takes.visual_anchor = None;
    }
    pub(crate) fn move_take_cursor(&mut self, bar: usize) {
        self.takes.move_cursor(bar);
    }
    pub(crate) fn set_take_scroll(&mut self, start: Option<usize>) {
        self.takes.bar_scroll_offset = start;
    }
    pub(crate) fn begin_growth(&mut self, passage: GrowingKeeps) {
        self.takes.growing_keeps = passage;
    }
    pub(crate) fn end_growth(&mut self) {
        self.takes.growing_keeps.clear();
    }

    pub(crate) fn grow_passage(&mut self, doc: &mut Document) -> bool {
        if !self.takes.growing_keeps.advance(doc, &self.perf) {
            return false;
        }
        let flags = self.perf.heard_flags().clone();
        self.perf.update_heard_project(doc.project(), &flags);
        true
    }
}
