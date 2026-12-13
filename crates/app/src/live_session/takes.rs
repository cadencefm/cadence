//! Take journals, selection and the lifetime of a rolling performance.
mod files;
pub(crate) use files::{PendingTake, TakeStamp};
mod summary;
pub use summary::TakeEventMarker;
use summary::TakeSummaryCache;

use super::LiveSession;
use crate::{overrides::GrowingKeeps, Document, HostIo};
use anyhow::Result;
use cadence_core::live::{Change, Landed, Performance};
use cadence_core::take::{Take, TakeJournal};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeGesture {
    Select { bar: usize, extend: bool },
    Range { start: usize, end: usize },
    All,
    Move(usize),
    Scroll(isize),
    Clear,
    Finish,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TakeRetention {
    /// A rolling capture or an automatically kept session journal.
    Unkept,
    Saved,
    /// Persistence failed. Only a successful explicit save or discard releases this take.
    NeedsRecovery,
}

/// A sweep keeps its anchor when the cursor crosses it. A fixed range
/// survives subsequent cursor motion.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    #[default]
    None,
    Extending(usize),
    Fixed {
        first: usize,
        last: usize,
    },
}

#[derive(Default)]
struct TakeCursor {
    bar: usize,
    scroll: Option<usize>,
    mark: Mark,
}

impl TakeCursor {
    fn marked(&self) -> Option<(usize, usize)> {
        match self.mark {
            Mark::None => None,
            Mark::Extending(anchor) => Some((anchor.min(self.bar), anchor.max(self.bar))),
            Mark::Fixed { first, last } => Some((first, last)),
        }
    }

    fn navigate(&mut self, gesture: TakeGesture, total: usize) -> Option<String> {
        use TakeGesture::*;
        let Some(limit) = total.checked_sub(1) else {
            *self = Self::default();
            return None;
        };
        let scroll = self.scroll.take();
        match gesture {
            Select { bar, extend } => {
                self.mark = if extend {
                    let anchor = match self.mark {
                        Mark::None => self.bar,
                        Mark::Fixed { first, .. } | Mark::Extending(first) => first,
                    };
                    Mark::Extending(anchor.min(limit))
                } else {
                    Mark::None
                };
                self.bar = bar.min(limit);
            }
            Range { start, end } => {
                let first = start.min(end).min(limit);
                let last = start.max(end).min(limit);
                self.mark = Mark::Fixed { first, last };
                self.bar = last;
                let length = last - first + 1;
                return Some(format!(
                    "Selected {length} take bar{} ({}–{})",
                    if length == 1 { "" } else { "s" },
                    first + 1,
                    last + 1
                ));
            }
            All => {
                self.mark = Mark::Fixed {
                    first: 0,
                    last: limit,
                };
                self.bar = limit;
                return Some(format!("Selected all {total} take bars"));
            }
            Move(bar) => self.bar = bar.min(limit),
            Clear => {
                self.mark = Mark::None;
                return Some("Cleared take range marks".to_owned());
            }
            Finish => {
                if let Some((first, last)) = self.marked() {
                    self.mark = Mark::Fixed { first, last };
                }
            }
            Scroll(delta) => {
                self.scroll = Some(
                    scroll
                        .unwrap_or(self.bar)
                        .saturating_add_signed(delta)
                        .min(limit),
                )
            }
        }
        None
    }
}

/// A rolling journal, its last sealed performance and their review state.
pub struct TakeSession {
    cursor: TakeCursor,
    armed: bool,
    active_retention: TakeRetention,
    last_retention: TakeRetention,
    cleanup_warning: Option<String>,
    active: Option<TakeJournal>,
    last: Option<Take>,
    last_sealed_path: Option<PathBuf>,
    session_dir: Option<PathBuf>,
    growing_keeps: GrowingKeeps,
    generation: u64,
    summary_cache: RefCell<Option<TakeSummaryCache>>,
}

impl TakeSession {
    pub(super) fn new(armed: bool) -> Self {
        Self {
            cursor: TakeCursor::default(),
            armed,
            active_retention: TakeRetention::Unkept,
            last_retention: TakeRetention::Unkept,
            cleanup_warning: None,
            active: None,
            last: None,
            last_sealed_path: None,
            session_dir: None,
            growing_keeps: Default::default(),
            generation: 0,
            summary_cache: RefCell::new(None),
        }
    }

    pub fn is_armed(&self) -> bool {
        self.armed
    }

    pub fn cursor_bar(&self) -> usize {
        self.cursor.bar
    }
    pub fn bar_scroll_offset(&self) -> Option<usize> {
        self.cursor.scroll
    }
    pub fn mark_range(&self) -> Option<(usize, usize)> {
        self.cursor.marked()
    }
    pub fn extending_mark(&self) -> bool {
        matches!(self.cursor.mark, Mark::Extending(_))
    }

    /// The command takes inclusive, one-based bars. Selection and review use zero-based indices.
    pub(crate) fn keep_selection(&self) -> crate::ParamOp {
        let (first, last) = self
            .cursor
            .marked()
            .unwrap_or((self.cursor.bar, self.cursor.bar));
        crate::ParamOp::KeepRange {
            start_bar: first + 1,
            end_bar: last + 1,
        }
    }

    pub(crate) fn is_recording(&self) -> bool {
        self.active.is_some()
    }

    pub fn recording(&self) -> Option<(u64, usize)> {
        self.active
            .as_ref()
            .map(|journal| (journal.start_step(), journal.len()))
    }

    pub fn is_capped(&self) -> bool {
        self.active.as_ref().is_some_and(TakeJournal::is_capped)
    }

    pub fn active_path(&self) -> Option<&Path> {
        self.active.as_ref()?.path.as_deref()
    }

    pub fn last_sealed_path(&self) -> Option<&Path> {
        self.last_sealed_path.as_deref()
    }

    /// Identifies the current recording or retained take across delayed file operations.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.summary_cache.get_mut().take();
    }

    fn retention(&self) -> TakeRetention {
        if self.active.is_some() {
            self.active_retention
        } else {
            self.last_retention
        }
    }

    pub(crate) fn recovery_notice(&self) -> Option<&'static str> {
        (self.retention() == TakeRetention::NeedsRecovery)
            .then_some("Take write failed · use Save Take to retry or discard the take")
    }

    /// Housekeeping never changes whether the recorded performance is safe.
    pub fn cleanup_warning(&self) -> Option<&str> {
        self.cleanup_warning.as_deref()
    }

    /// A failed write must be resolved before leaving or recording over this performance.
    pub fn require_saved_recovery(&self) -> Result<()> {
        if let Some(message) = self.recovery_notice() {
            anyhow::bail!(message);
        }
        Ok(())
    }

    pub(crate) fn event_count(&self) -> Option<usize> {
        match &self.active {
            Some(journal) => Some(journal.len()),
            None => self.last.as_ref().map(|take| take.events.len()),
        }
    }

    /// A failed write protects even a performance with no changes.
    pub(crate) fn needs_confirmation(&self) -> bool {
        match self.retention() {
            TakeRetention::Saved => false,
            TakeRetention::NeedsRecovery => true,
            TakeRetention::Unkept => self.event_count().is_some_and(|count| count > 0),
        }
    }

    fn record(&mut self, landed: &[Landed]) {
        let Some(journal) = &mut self.active else {
            return;
        };
        let before = journal.len();
        journal.record(landed);
        if journal.len() != before && self.active_retention == TakeRetention::Saved {
            self.active_retention = TakeRetention::Unkept;
        }
    }

    pub(crate) fn has_material(&self) -> bool {
        self.active.is_some() || self.last.is_some()
    }

    pub(crate) fn snapshot(&self, next_step: u64) -> Option<Take> {
        match &self.active {
            Some(journal) => Some(journal.snapshot(next_step)),
            None => self.last.clone(),
        }
    }

    fn save(
        &mut self,
        io: &dyn HostIo,
        path: &Path,
        mode: cadence_core::store::WriteMode,
        next_step: u64,
    ) -> Result<Take> {
        use anyhow::Context;
        let take = self
            .snapshot(next_step)
            .context("No take has been recorded yet")?;
        let retention = if self.active.is_some() {
            &mut self.active_retention
        } else {
            &mut self.last_retention
        };
        if let Err(error) = io.save_take(path, &take, mode) {
            if *retention != TakeRetention::Saved {
                *retention = TakeRetention::NeedsRecovery;
            }
            return Err(error.context("Could not save take · use Save Take to retry"));
        }
        *retention = TakeRetention::Saved;
        Ok(take)
    }

    pub(super) fn open_journal(
        &mut self,
        io: &dyn HostIo,
        performance: &Performance,
        filter_grooves: &[cadence_core::filter_patterns::FilterEnvPreset],
    ) -> Result<()> {
        anyhow::ensure!(!self.is_recording(), "A take is already recording");
        self.require_saved_recovery()?;
        let (path, sink) = match &self.session_dir {
            Some(dir) => {
                let (path, sink) = io.create_take_sink(dir)?;
                (Some(path), Some(sink))
            }
            None => (None, None),
        };
        let mut journal = TakeJournal::open_with_sink(
            path,
            sink,
            performance.heard(),
            performance.heard_flags(),
            performance.active(),
            performance.next_step,
            Some(performance.heard_segment()),
            filter_grooves.to_vec(),
        )?;
        // The take header includes lane overrides. Values already held when
        // recording starts become the first events at that same step.
        for &(target, value) in performance.live_values() {
            journal.record(&[Landed {
                at: performance.next_step,
                change: Change::LiveValue {
                    target,
                    value: Some(value),
                },
                label: "Initial live value".into(),
            }]);
        }
        self.start_recording(journal);
        Ok(())
    }

    fn start_recording(&mut self, journal: TakeJournal) {
        self.cursor = TakeCursor::default();
        self.active = Some(journal);
        self.active_retention = TakeRetention::Unkept;
        self.bump_generation();
    }

    /// Publish a sealed take before housekeeping. A failed sink still hands its
    /// complete performance to the Take deck without claiming a sealed file.
    fn finish_recording(&mut self, end_step: u64, io: &dyn HostIo) -> Result<()> {
        use cadence_core::take::TakeSealError;
        let Some(journal) = self.active.take() else {
            return Ok(());
        };
        self.bump_generation();
        self.cleanup_warning = None;
        let path = journal.path.clone();
        match journal.seal(end_step) {
            Ok(None) => Ok(()),
            Ok(Some(take)) => {
                self.last = Some(take);
                self.last_sealed_path = path;
                self.last_retention = self.active_retention;
                self.cleanup_warning = self.last_sealed_path.as_deref().and_then(|path| {
                    io.prune_take_journals(path, cadence_core::store::DEFAULT_UNKEPT_TAKES)
                        .err()
                        .map(|error| format!("Take sealed · journal cleanup failed: {error:#}"))
                });
                Ok(())
            }
            Err(TakeSealError::Write { source, take }) => {
                self.last = Some(*take);
                self.last_sealed_path = None;
                self.last_retention = TakeRetention::NeedsRecovery;
                Err(source.context("Take retained in memory · use Save Take to retry"))
            }
            Err(TakeSealError::Discard(error)) => {
                self.cleanup_warning =
                    Some(format!("Empty take · journal cleanup failed: {error:#}"));
                Ok(())
            }
        }
    }

    fn load(&mut self, take: Take, path: Option<PathBuf>) {
        self.last = Some(take);
        self.last_sealed_path = path;
        self.last_retention = TakeRetention::Saved;
        self.cleanup_warning = None;
        self.cursor = TakeCursor::default();
        self.bump_generation();
    }

    fn discard(&mut self, io: &dyn HostIo, playing: bool) -> bool {
        let had_active = self.active.is_some();
        let had_last = self.last.is_some();
        // Only the displayed take is being discarded. The previous sealed
        // journal, if any, still participates in normal rolling retention.
        let cleanup = if let Some(journal) = self.active.take() {
            journal.discard()
        } else if let Some(path) = self
            .last_sealed_path
            .as_deref()
            .filter(|_| self.last_retention != TakeRetention::Saved)
        {
            io.discard_take_journal(path)
        } else {
            Ok(())
        };
        self.cleanup_warning = cleanup
            .err()
            .map(|error| format!("Take discarded · journal cleanup failed: {error:#}"));
        self.last_sealed_path = None;
        self.last = None;
        self.last_retention = TakeRetention::Unkept;
        self.cursor = TakeCursor::default();
        if had_active && playing {
            self.armed = false;
        }
        self.bump_generation();
        had_active || had_last
    }
}

impl LiveSession {
    pub(crate) fn takes(&self) -> &TakeSession {
        &self.takes
    }
    /// Publish the new arm setting only once its recording transition succeeds.
    pub(crate) fn arm_take(&mut self, armed: bool, io: &dyn HostIo) -> Result<()> {
        if !armed {
            self.finish_take(io)?;
        } else if self.perf.playing && !self.perf.audition.is_some_and(|a| a.solo) {
            self.start_take(io)?;
        } else if !self.takes.armed {
            self.takes.require_saved_recovery()?;
        }
        self.takes.armed = armed;
        Ok(())
    }
    pub(crate) fn set_takes_dir(&mut self, dir: PathBuf) {
        self.takes.session_dir = Some(dir);
    }
    pub(super) fn record_changes(&mut self, landed: &[Landed]) {
        self.takes.record(landed);
    }

    pub(crate) fn advance_take(&mut self, next_step: u64) {
        if let Some(take) = self.takes.active.as_mut() {
            take.advance_to(next_step);
        }
    }

    pub(crate) fn finish_take(&mut self, io: &dyn HostIo) -> Result<()> {
        if self.takes.is_recording() {
            self.land_due();
            self.takes.finish_recording(self.perf.next_step, io)?;
        }
        Ok(())
    }

    pub(crate) fn open_take(&mut self, io: &dyn HostIo) -> Result<Vec<Landed>> {
        if self.takes.armed {
            self.start_take(io)
        } else {
            Ok(Vec::new())
        }
    }

    fn start_take(&mut self, io: &dyn HostIo) -> Result<Vec<Landed>> {
        if self.takes.is_recording() {
            return Ok(Vec::new());
        }
        // The header describes the audible state at this boundary. Only retire
        // pending changes once the sink has accepted that starting state.
        let mut performance = self.perf.clone();
        let landed = performance.land_due();
        self.takes
            .open_journal(io, &performance, &self.filter_grooves)?;
        self.perf = performance;
        Ok(landed)
    }

    pub(crate) fn navigate_take(&mut self, gesture: TakeGesture, count: usize) -> Option<String> {
        self.takes.cursor.navigate(gesture, count)
    }

    pub(crate) fn begin_growth(&mut self, passage: GrowingKeeps) {
        self.takes.growing_keeps = passage;
    }
    pub(crate) fn end_growth(&mut self) {
        self.takes.growing_keeps.clear();
    }

    pub(crate) fn plan_growth(
        &mut self,
        doc: &Document,
    ) -> Result<Option<crate::overrides::KeepExtension>> {
        self.takes.growing_keeps.plan(doc, &self.perf)
    }
}

#[cfg(test)]
mod tests {
    use crate::App;
    use cadence_core::config::UserConfig;
    use cadence_core::material::{Boundary, Launchable, Project};
    use std::io::ErrorKind;
    use std::path::Path;

    #[test]
    fn take_selection_stays_inside_available_bars() {
        use super::{TakeCursor, TakeGesture::*};
        let mut cursor = TakeCursor::default();
        cursor.navigate(Range { start: 4, end: 1 }, 3);
        assert_eq!(cursor.marked(), Some((1, 2)));
        cursor.navigate(
            Select {
                bar: 0,
                extend: true,
            },
            3,
        );
        cursor.navigate(Finish, 3);
        cursor.navigate(Move(2), 3);
        assert_eq!(cursor.marked(), Some((0, 1)));
        cursor.navigate(Range { start: 0, end: 3 }, 0);
        assert_eq!(cursor.marked(), None);
        assert_eq!(cursor.bar, 0);
    }

    fn recording_on_full_disk() -> (App, std::sync::Arc<crate::MemoryHostIo>) {
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "song.json".into(), io.clone()).unwrap();
        app.attach_session("/virtual/session".into(), None).unwrap();
        app.apply_config(UserConfig {
            auto_record_takes: true,
            ..UserConfig::default()
        })
        .unwrap();
        io.fail_next_take_seal(ErrorKind::StorageFull);
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        app.live(crate::LiveOp::Advance { steps: 8 }).unwrap();
        (app, io)
    }

    #[test]
    fn failed_seal_keeps_every_landed_event_once_until_save_and_rearm() {
        let (mut app, io) = recording_on_full_disk();
        let lane = &app.document().project().lanes[0];
        let entry = Launchable::new(lane.placements[0].node);
        let label = app.playback().lane_launch_label(lane.id, entry.node);
        app.live(crate::LiveOp::Launch {
            lane: lane.id,
            entry,
            at: Some(Boundary::Now),
        })
        .unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 12,
            next_step: 12,
            playing: true,
            ..Default::default()
        });
        let before = app.config().clone();
        let visible = app.editor().workspace().monitor_visible();
        let error = app
            .apply_config(UserConfig {
                auto_record_takes: false,
                show_output_monitor: !visible,
                default_preset: 3,
                ..before.clone()
            })
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            ErrorKind::StorageFull
        );
        assert!(error.to_string().contains("Save Take"));
        assert_eq!(app.config(), &before);
        assert_eq!(app.editor().workspace().monitor_visible(), visible);
        assert!(app.playback().takes().is_armed());
        assert!(app.playback().takes().active_path().is_none());
        assert!(app.playback().takes().last_sealed_path().is_none());
        assert!(app.playback().takes().recording().is_none());
        assert!(app.playback().takes().require_saved_recovery().is_err());
        app.live(crate::LiveOp::Stop).unwrap();
        assert!(app.live(crate::LiveOp::Play { playing: true }).is_err());
        assert!(!app.playback().playing());
        assert!(!app.studio(crate::StudioCommand::Quit).unwrap().quit);
        app.studio(crate::StudioCommand::DiscardTake).unwrap();
        assert!(app.bindings().confirming());
        app.press_keys(["Esc"]).unwrap();
        app.session(crate::SessionOp::LoadTake {
            path: "other.take.jsonl".into(),
        })
        .unwrap();
        assert!(app.bindings().confirming());
        app.press_keys(["Esc"]).unwrap();
        let path = Path::new("rescued.take.jsonl");
        app.session(crate::SessionOp::SaveTake {
            path: Some(path.into()),
        })
        .unwrap();
        let saved = io.saved_take(path).unwrap();
        assert_eq!(saved.end_step, 12);
        assert_eq!(saved.events.len(), 1);
        assert_eq!(
            (saved.events[0].at, saved.events[0].label.as_str()),
            (8, label.as_str())
        );
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        assert_eq!(app.playback().takes().recording(), Some((0, 0)));
    }

    #[test]
    fn stop_still_halts_playback_when_the_take_cannot_be_written() {
        let (mut app, _) = recording_on_full_disk();
        let outcome = app.live(crate::LiveOp::Stop).unwrap();
        assert!(!app.playback().playing());
        assert!(outcome
            .transport
            .contains(&crate::TransportIntent::Play { playing: false }));
        assert!(app.status().contains("Save Take"));
        assert_eq!(app.playback().current_take().unwrap().end_step, 8);
        assert!(app.live(crate::LiveOp::Play { playing: true }).is_err());
        app.session(crate::SessionOp::SaveTake { path: None })
            .unwrap();
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        assert_eq!(app.playback().takes().recording(), Some((0, 0)));
    }

    #[test]
    fn quit_never_drops_a_failed_take_even_without_events() {
        let (mut app, _) = recording_on_full_disk();
        assert!(!app.studio(crate::StudioCommand::Quit).unwrap().quit);
        assert!(app.status().contains("Save Take"));
        assert!(app.playback().current_take().unwrap().events.is_empty());
        assert!(!app.studio(crate::StudioCommand::Quit).unwrap().quit);
        app.session(crate::SessionOp::DiscardTake).unwrap();
        assert!(app.bindings().confirming());
        app.press_keys(["y"]).unwrap();
        assert!(app.playback().current_take().is_none());
        assert!(app.studio(crate::StudioCommand::Quit).unwrap().quit);
    }

    #[test]
    fn confirming_project_discard_still_protects_the_take() {
        let (mut app, _) = recording_on_full_disk();
        app.author(crate::ScoreEdit::SetTempo { bpm: 137.0 })
            .unwrap();
        assert!(!app.studio(crate::StudioCommand::Quit).unwrap().quit);
        assert!(app.bindings().confirming());
        assert!(app.press_keys(["y"]).is_err());
        assert!(app.playback().takes().require_saved_recovery().is_err());
        assert!(app.document().dirty());
        assert!(!app.studio(crate::StudioCommand::Quit).unwrap().quit);
        app.session(crate::SessionOp::SaveTake { path: None })
            .unwrap();
        assert!(app.playback().takes().require_saved_recovery().is_ok());
        app.studio(crate::StudioCommand::Quit).unwrap();
        assert!(app.press_keys(["y"]).unwrap()[0].quit);
    }
}
