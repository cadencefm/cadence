//! Take journals, selection and the lifetime of a rolling performance.
use super::{LiveSession, TakeSession};
use crate::{overrides::GrowingKeeps, state::TakeEnd, Approved, Document, HostIo};
use anyhow::{Context, Result};
use cadence_core::assets::SampleRelocation;
use cadence_core::live::{Change, Landed, Performance};
use cadence_core::take::{Take, TakeJournal};
use std::path::PathBuf;

/// Both the rolling performance and the previous take can still be exported.
pub(crate) struct PreparedTakeMove {
    active: Option<cadence_core::take::relocation::PreparedJournal>,
    last: Option<Take>,
}

impl LiveSession {
    pub(crate) fn prepare_take_move(
        &self,
        io: &dyn HostIo,
        paths: &mut SampleRelocation,
        resolve: impl Fn(&str) -> Option<String>,
    ) -> Result<PreparedTakeMove> {
        let active = match &self.takes.active {
            Some(journal) => journal.prepare_relocation(paths, &resolve, |original| {
                let dir = original
                    .parent()
                    .context("Recording has no journal folder")?;
                let path = io.next_session_take_path(dir)?;
                let sink = io.open_take_sink(&Approved::unused(&path))?;
                Ok((path, sink))
            })?,
            None => None,
        };
        let last = self
            .takes
            .last
            .clone()
            .and_then(|mut take| take.relocate_samples(paths, &resolve).then_some(take));
        Ok(PreparedTakeMove { active, last })
    }

    pub(crate) fn finish_take_move(&mut self, prepared: PreparedTakeMove) {
        if let (Some(next), Some(active)) = (prepared.active, &mut self.takes.active) {
            next.publish(active);
        }
        if let Some(take) = prepared.last {
            self.takes.last = Some(take);
        }
    }

    /// Closing a project can seal a rolling take or discard an empty
    /// recording and leave the previous take selected. Resolve both before
    /// touching capture, including any changes due at the seal boundary.
    pub(crate) fn retained_take_paths(
        &self,
        resolve: impl Fn(&str) -> Option<String>,
    ) -> Result<SampleRelocation> {
        let mut paths = SampleRelocation::default();
        if let Some(active) = &self.takes.active {
            active
                .snapshot(self.perf.next_step)
                .relocate_samples(&mut paths, &resolve);
            for event in self.perf.clone().land_due() {
                if let Change::Song { project, edits } = event.change {
                    if let Some(edits) = edits {
                        paths.for_edits(&mut edits.to_vec(), &resolve);
                    } else {
                        paths.include(&project, |_, locator| resolve(locator));
                    }
                }
            }
        }
        if let Some(last) = &self.takes.last {
            last.clone().relocate_samples(&mut paths, &resolve);
        }
        paths.validate()?;
        Ok(paths)
    }

    pub(crate) fn relocate_retained_take(&mut self, mut paths: SampleRelocation) {
        if let Some(take) = &mut self.takes.last {
            take.relocate_samples(&mut paths, &|_| None);
        }
    }

    pub(crate) fn takes(&self) -> &TakeSession {
        &self.takes
    }
    /// Publish the new arm setting only once its recording transition succeeds.
    pub(crate) fn arm_take(&mut self, armed: bool, io: &dyn HostIo) -> Result<TakeEnd> {
        let mut end = TakeEnd::default();
        if !armed {
            end = self.finish_take(io)?;
        } else if self.perf.playing && !self.perf.audition.is_some_and(|a| a.solo) {
            self.start_take(io)?;
        } else if !self.takes.armed {
            self.takes.require_saved_recovery()?;
        }
        self.takes.armed = armed;
        Ok(end)
    }
    pub(crate) fn set_takes_dir(&mut self, dir: PathBuf) {
        self.takes.session_dir = Some(dir);
    }
    pub(crate) fn save_take(&mut self, io: &dyn HostIo, to: &crate::Approved) -> Result<Take> {
        self.takes.save(io, to, self.perf.next_step)
    }

    pub(crate) fn current_take(&self) -> Option<Take> {
        self.takes.snapshot(self.perf.next_step)
    }

    pub(super) fn record_changes(&mut self, landed: &[Landed]) {
        self.takes.record(landed);
    }

    pub(crate) fn advance_take(&mut self, next_step: u64) {
        if let Some(take) = self.takes.active.as_mut() {
            take.advance_to(next_step);
        }
    }

    pub(crate) fn finish_take(&mut self, io: &dyn HostIo) -> Result<TakeEnd> {
        if self.takes.active.is_none() {
            return Ok(TakeEnd::default());
        }
        self.land_due();
        self.takes.finish_recording(io, self.perf.next_step)
    }

    pub(crate) fn discard_take(&mut self, io: &dyn HostIo) -> Option<TakeEnd> {
        self.takes.discard(io, self.perf.playing)
    }

    pub(crate) fn open_take(&mut self, io: &dyn HostIo) -> Result<Vec<Landed>> {
        if self.takes.armed {
            self.start_take(io)
        } else {
            Ok(Vec::new())
        }
    }

    fn start_take(&mut self, io: &dyn HostIo) -> Result<Vec<Landed>> {
        if self.takes.active.is_some() {
            return Ok(Vec::new());
        }
        // The header describes the audible state at this boundary. Only retire
        // pending changes once the sink has accepted that starting state.
        let mut performance = self.perf.clone();
        let landed = performance.land_due();
        let journal = self.create_journal(io, &performance)?;
        self.takes.start_recording(journal);
        self.perf = performance;
        Ok(landed)
    }

    pub(super) fn create_journal(
        &self,
        io: &dyn HostIo,
        performance: &Performance,
    ) -> Result<TakeJournal> {
        self.takes.require_saved_recovery()?;
        let (path, sink) = match &self.takes.session_dir {
            Some(dir) => {
                let path = io.next_session_take_path(dir)?;
                let sink = io.open_take_sink(&Approved::unused(&path))?;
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
        Ok(journal)
    }

    pub(crate) fn load_take(&mut self, take: Take, path: Option<PathBuf>) {
        self.takes.load(take, path);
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

    pub(crate) fn plan_growth(
        &mut self,
        doc: &Document,
    ) -> Result<Option<crate::overrides::KeepExtension>> {
        self.takes.growing_keeps.plan(doc, &self.perf)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Action, App, RadialCommand};
    use cadence_core::config::UserConfig;
    use cadence_core::live::Change;
    use cadence_core::material::Project;
    use cadence_core::store::Destination;
    use cadence_core::take::{MemoryJournalSink, TakeJournal};
    use std::io::ErrorKind;
    use std::path::Path;

    fn recording_on_full_disk() -> App {
        let mut app = App::new_in_memory(Project::demo(), "song.json".into()).unwrap();
        app.apply_config(UserConfig {
            auto_record_takes: true,
            ..UserConfig::default()
        })
        .unwrap();
        let sink = MemoryJournalSink::with_on_seal(|_| {
            Err(std::io::Error::from(ErrorKind::StorageFull).into())
        });
        let journal = TakeJournal::open_with_sink(
            Some("session/rolling.take.jsonl".into()),
            Some(Box::new(sink)),
            app.project(),
            app.flags(),
            &[],
            0,
            Some(app.session().performance().heard_segment()),
        )
        .unwrap();
        app.session_mut().takes.start_recording(journal);
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(8);
        app
    }

    #[test]
    fn failed_seal_keeps_every_landed_event_once_until_save_and_rearm() {
        let mut app = recording_on_full_disk();
        app.session_mut()
            .perf
            .enqueue(8, Change::ReleaseAll, "release".into());
        app.session_mut().set_clock(12, 12, true);
        let before = app.config().clone();
        let visible = app.monitor_visible();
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
        assert_eq!(app.monitor_visible(), visible);
        assert!(app.takes().armed);
        assert!(app.active_take_path().is_none());
        assert!(app.last_sealed_take_path().is_none());
        assert!(app.take_recording().is_none());
        assert!(app.takes().require_saved_recovery().is_err());
        app.apply(Action::Stop).unwrap();
        assert!(app.apply(Action::Play { playing: true }).is_err());
        assert!(!app.playing());
        assert!(!app.request_quit().quit);
        app.execute_radial_command(RadialCommand::DiscardTake)
            .unwrap();
        assert!(app.in_confirm_mode());
        app.press_keys(["Esc"]).unwrap();
        app.apply(Action::LoadTake {
            path: "other.take.jsonl".into(),
        })
        .unwrap();
        assert!(app.in_confirm_mode());
        app.press_keys(["Esc"]).unwrap();
        let path = Path::new("rescued.take.jsonl");
        app.apply(Action::SaveTake {
            to: Some(Destination::unused(path)),
        })
        .unwrap();
        let saved = app.current_take().unwrap();
        assert_eq!(saved.end_step, 12);
        assert_eq!(saved.events.len(), 1);
        assert_eq!(
            (saved.events[0].at, saved.events[0].label.as_str()),
            (8, "release")
        );
        assert_eq!(
            app.host_io().load_take(path, false).unwrap().events.len(),
            1
        );
        app.apply(Action::Play { playing: true }).unwrap();
        assert_eq!(app.take_recording(), Some((0, 0)));
    }

    #[test]
    fn stop_still_halts_playback_when_the_take_cannot_be_written() {
        let mut app = recording_on_full_disk();
        let outcome = app.apply(Action::Stop).unwrap();
        assert!(!app.playing());
        assert!(outcome
            .transport
            .contains(&crate::TransportIntent::Play { playing: false }));
        assert!(app.status().contains("Save Take"));
        assert_eq!(app.current_take().unwrap().end_step, 8);
        assert!(app.apply(Action::Play { playing: true }).is_err());
        app.apply(Action::SaveTake { to: None }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        assert_eq!(app.take_recording(), Some((0, 0)));
    }

    #[test]
    fn quit_never_drops_a_failed_take_even_without_events() {
        let mut app = recording_on_full_disk();
        assert!(!app.request_quit().quit);
        assert!(app.status().contains("Save Take"));
        assert!(app.current_take().unwrap().events.is_empty());
        assert!(!app.request_quit().quit);
        app.request_discard_take().unwrap();
        assert!(app.in_confirm_mode());
        app.press_keys(["y"]).unwrap();
        assert!(app.current_take().is_none());
        assert!(app.request_quit().quit);
    }

    #[test]
    fn discarding_a_take_that_could_not_be_written_removes_the_half_that_was() {
        let mut app = recording_on_full_disk();
        app.set_session_takes_dir("session".into());
        let partial = Path::new("session/rolling.take.jsonl");
        let written = app.current_take().unwrap();
        app.host_io()
            .save_take(&crate::Approved::unused(partial), &written)
            .unwrap();
        app.apply(Action::Stop).unwrap();
        assert!(app.last_sealed_take_path().is_none());
        app.apply(Action::DiscardTake).unwrap();
        assert!(!app.host_io().is_file(partial));
        assert_eq!(app.status(), "Discarded take");
    }

    #[test]
    fn confirming_project_discard_still_protects_the_take() {
        let mut app = recording_on_full_disk();
        app.apply(Action::SetTempo { bpm: 137.0 }).unwrap();
        assert!(!app.request_quit().quit);
        assert!(app.in_confirm_mode());
        assert!(app.press_keys(["y"]).is_err());
        assert!(app.takes().require_saved_recovery().is_err());
        assert!(app.dirty());
        assert!(!app.request_quit().quit);
        app.apply(Action::SaveTake { to: None }).unwrap();
        assert!(app.takes().require_saved_recovery().is_ok());
        app.request_quit();
        assert!(app.press_keys(["y"]).unwrap()[0].quit);
    }

    #[test]
    fn project_move_keeps_the_previous_recording_until_the_new_stream_is_accepted() {
        use cadence_core::assets::SampleRelocation;
        use cadence_core::material::Edit;
        use cadence_core::rack::RackPatch;
        use cadence_formats::take::{
            load_take, open_disk_journal_sink, open_disk_journal_sink_with_limit,
        };

        let folder = tempfile::tempdir().unwrap();
        let old = folder.path().join("original.take.jsonl");
        let next = folder.path().join("continued.take.jsonl");
        let patch = |name: &str| {
            let mut voice = RackPatch::default_sampler();
            voice.sampler_modules_mut().next().unwrap().2.path = Some(name.into());
            voice
        };
        let mut song = Project::demo();
        let rack = song.racks[0].id;
        *song.racks[0].voice_patch_mut().unwrap() = patch("./kick.wav");
        let mut active = TakeJournal::open_with_sink(
            Some(old.clone()),
            Some(open_disk_journal_sink(old.clone()).unwrap()),
            &song,
            &Default::default(),
            &[],
            2,
            None,
        )
        .unwrap();
        let edit = Edit::UpdateRackVoice {
            id: rack,
            voice: patch("./snare.wav"),
        };
        song.apply_transaction_validated(std::slice::from_ref(&edit))
            .unwrap();
        active.record_song(5, Some(vec![edit]), &song, "Snare");
        *song.racks[0].voice_patch_mut().unwrap() = patch("./hat.wav");
        active.record_song(9, None, &song, "Hat");
        active.advance_to(17);
        let resolve = |path: &str| Some(format!("../session/{}", path.strip_prefix("./")?));
        let mut paths = SampleRelocation::default();
        let rejected = active.prepare_relocation(&mut paths, &resolve, |_| {
            Ok((
                next.clone(),
                open_disk_journal_sink_with_limit(next.clone(), 32)?,
            ))
        });
        assert!(rejected.is_err());
        assert!(!next.exists());

        let open = |_: &Path| Ok((next.clone(), open_disk_journal_sink(next.clone())?));
        let staged = active
            .prepare_relocation(&mut paths, &resolve, open)
            .unwrap()
            .unwrap();
        assert!(next.exists());
        drop(staged);
        assert!(!next.exists());
        assert_eq!(active.path.as_ref(), Some(&old));
        active.record_flags(18, Default::default(), "Unmuted");

        let staged = active
            .prepare_relocation(&mut paths, &resolve, open)
            .unwrap()
            .unwrap();
        staged.publish(&mut active);
        let original = load_take(&old).unwrap();
        assert_eq!(original.end_step, 18);
        assert_eq!(active.path.as_ref(), Some(&next));
        active.record_flags(20, Default::default(), "Ready");
        active.seal(28).unwrap();
        let continued = load_take(&next).unwrap();
        assert_eq!(continued.end_step, 28);
        assert_eq!(
            continued.events.iter().map(|e| e.at).collect::<Vec<_>>(),
            [5, 9, 18, 20]
        );
        let samples = |take: &cadence_core::take::Take| {
            take.states()
                .unwrap()
                .into_iter()
                .take(3)
                .map(|(_, state)| {
                    state.project.racks[0]
                        .voice_patch()
                        .unwrap()
                        .sampler_modules()
                        .next()
                        .unwrap()
                        .3
                        .path
                        .clone()
                        .unwrap()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            samples(&original),
            ["./kick.wav", "./snare.wav", "./hat.wav"]
        );
        assert_eq!(
            samples(&continued),
            [
                "../session/kick.wav",
                "../session/snare.wav",
                "../session/hat.wav"
            ]
        );
    }
}
