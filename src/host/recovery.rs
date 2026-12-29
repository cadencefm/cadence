//! Crash-recovery autosave for the running session.
use anyhow::{Context, Result};
use cadence_app::App;
use cadence_core::material::Project;
use cadence_core::mixer::LiveFlags;
use cadence_core::store::InstanceLock;
use cadence_formats::project::{InterruptedWork, RecoverySnapshot, SessionRecovery};
use std::time::{Duration, Instant};

const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(2);

/// Throttled atomic crash-recovery autosave for one locked session directory.
///
/// It keeps the session locked for as long as it lives. Without a session directory it
/// writes nothing.
#[derive(Default)]
pub struct RecoverySync {
    session: Option<SessionRecovery>,
    discarded: bool,
    recovered: Option<Recovered>,
    /// Unsaved work that began in this session.
    own: Option<Snapshot>,
    last_write: Option<Instant>,
}

/// Work an interrupted session left, back in the song or waiting behind an undo. Saving,
/// replacing or discarding the song ends it only while the song holds it.
struct Recovered {
    snapshot: Snapshot,
    /// The song as it was restored.
    restored: (Project, LiveFlags),
    /// [`cadence_app::Document::recoveries_settled`] when it was restored.
    settled_before: u64,
}

impl Recovered {
    fn is_settled(&self, app: &App) -> bool {
        let (project, flags) = &self.restored;
        self.settled_before != app.document().recoveries_settled()
            || (!app.dirty() && app.committed_project() == project && app.flags() == flags)
    }

    /// Take edits made after the recovery out of its snapshot. They may have replaced some of
    /// the recovered work.
    fn rewind(&mut self) {
        let (project, flags) = &self.restored;
        if self.snapshot.holds.is_some() && self.snapshot.file.update(project, flags).is_ok() {
            self.snapshot.holds = None;
        }
    }
}

/// A snapshot on disk and the state of the song it holds.
struct Snapshot {
    file: RecoverySnapshot,
    /// Mutes and solos change without advancing the revision. None while the file holds
    /// recovered work just as it was restored.
    holds: Option<(u64, LiveFlags)>,
}

impl Snapshot {
    fn start(session: &mut SessionRecovery, app: &App) -> Result<Self> {
        let file = session.start(app.committed_project(), app.flags())?;
        Ok(Self {
            file,
            holds: Some((app.revision(), app.flags().clone())),
        })
    }

    fn update(&mut self, app: &App) -> Result<()> {
        self.file.update(app.committed_project(), app.flags())?;
        self.holds = Some((app.revision(), app.flags().clone()));
        Ok(())
    }

    fn is_current(&self, app: &App) -> bool {
        self.holds
            .as_ref()
            .is_some_and(|(revision, flags)| *revision == app.revision() && flags == app.flags())
    }
}

impl RecoverySync {
    /// Autosave beside any snapshots an interrupted session left behind.
    pub fn new(lock: InstanceLock) -> Result<Self> {
        Ok(Self {
            session: Some(SessionRecovery::open(lock)?),
            ..Self::default()
        })
    }

    /// Bring the newest readable snapshot back into `app` and keep it up to date until its
    /// work is saved or discarded.
    pub fn restore(lock: InstanceLock, app: &mut App) -> Result<Self> {
        let mut session = SessionRecovery::open(lock)?;
        let (file, work) = session
            .restore()?
            .context("No crash-recovery snapshot found for this song")?;
        let skipped = skipped_note(&work);
        app.restore_recovered_snapshot(work.project, work.flags)?;
        if !app.dirty() {
            app.set_status("The saved song already has the work from the interrupted session");
        }
        let remaining = match work.earlier {
            0 => None,
            1 => Some("1 earlier snapshot remains".to_owned()),
            count => Some(format!("{count} earlier snapshots remain")),
        };
        if let Some(remaining) = remaining {
            app.set_status(format!("{} · {remaining}", app.status()));
        }
        if let Some(note) = skipped {
            app.prepend_status_warning(note);
        }
        for snapshot in work.unreadable {
            eprintln!("cadence: warning: {:#}", snapshot.into_error());
        }
        Ok(Self {
            session: Some(session),
            recovered: Some(Recovered {
                snapshot: Snapshot { file, holds: None },
                restored: (app.committed_project().clone(), app.flags().clone()),
                settled_before: app.document().recoveries_settled(),
            }),
            ..Self::default()
        })
    }

    /// What a launch without `--recover` tells the musician about interrupted work. It
    /// offers a restore only when [`Self::restore`] would find something to bring back.
    pub fn notice(&self) -> Option<String> {
        let work = match self.session.as_ref()?.newest() {
            Ok(work) => work?,
            Err(error) => return Some(format!("{error:#}")),
        };
        let found = work.earlier + 1 + work.unreadable.len();
        Some(match skipped_note(&work) {
            Some(note) => format!(
                "{note} · {found} crash-recovery snapshots found · restart with --recover to \
                 restore an earlier one"
            ),
            None if found > 1 => format!(
                "{found} crash-recovery snapshots found · restart with --recover to restore the \
                 newest"
            ),
            None => "Crash-recovery snapshot found · restart with --recover to restore".to_owned(),
        })
    }

    /// Drop the unsaved work in the song after an explicit `"Discard & Quit"` and stop
    /// autosaving. An undone recovery is not in the song, so it waits for the next launch.
    pub fn discard(&mut self, app: &App) {
        self.discarded = true;
        if app.document().contains_recovered_work() {
            self.end_recovered();
        }
        self.end_own();
    }

    pub fn sync(&mut self, app: &App) {
        self.finish(app);
        let Some(session) = &mut self.session else {
            return;
        };
        if self.discarded || !app.dirty() {
            return;
        }
        // Once the recovery is undone, the song no longer holds that work, so later edits
        // must not overwrite it.
        let snapshot = match &mut self.recovered {
            Some(recovered) if app.document().contains_recovered_work() => {
                Some(&mut recovered.snapshot)
            }
            _ => self.own.as_mut(),
        };
        if snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.is_current(app))
            || self
                .last_write
                .is_some_and(|at| at.elapsed() < AUTOSAVE_INTERVAL)
        {
            return;
        }
        let written = match snapshot {
            Some(snapshot) => snapshot.update(app),
            None => Snapshot::start(session, app).map(|started| self.own = Some(started)),
        };
        if written.is_ok() {
            self.last_write = Some(Instant::now());
        }
    }

    /// End each of this session's snapshots whose work no longer depends on it.
    pub fn finish(&mut self, app: &App) {
        let contains_recovered_work = app.document().contains_recovered_work();
        match &mut self.recovered {
            Some(recovered) if recovered.is_settled(app) => self.end_recovered(),
            Some(recovered) if !contains_recovered_work || !app.dirty() => recovered.rewind(),
            _ => {}
        }
        // The recovered snapshot takes over again when a redo brings its work back.
        if !app.dirty() || (self.recovered.is_some() && contains_recovered_work) {
            self.end_own();
        }
    }

    fn end_recovered(&mut self) {
        if let Some(recovered) = self.recovered.take() {
            recovered.snapshot.file.remove();
        }
    }

    fn end_own(&mut self) {
        if let Some(own) = self.own.take() {
            own.file.remove();
        }
    }
}

/// Name the newest work that cannot be brought back, so it is not mistaken for lost.
fn skipped_note(work: &InterruptedWork) -> Option<String> {
    let (newest, others) = work.unreadable.split_first()?;
    let name = newest.path.file_name()?.to_string_lossy();
    Some(match others.len() {
        0 => format!("Could not read the newer {name}"),
        count => format!("Could not read the newer {name} and {count} more"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{apply_outcome_with_hooks, OutcomeHooks};
    use super::*;
    use cadence_app::Action;
    use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
    use cadence_core::mixer::RackRef;
    use cadence_core::store::Destination;
    use cadence_core::store::SessionDir;
    use cadence_formats::project::load_document;
    use std::path::Path;

    /// One launch of the editor on the same song. Dropping it is a crash.
    struct Launch {
        app: App,
        recovery: RecoverySync,
    }

    impl OutcomeHooks for RecoverySync {
        fn on_state_synced(&mut self, app: &App) {
            self.sync(app);
        }
        fn on_discard_recovery(&mut self, app: &App) {
            self.discard(app);
        }
    }

    impl Launch {
        fn app(dir: &Path) -> App {
            App::new_in_memory(Project::demo(), dir.join("song.json")).unwrap()
        }

        fn normal(dir: &Path) -> Self {
            let mut launch = Self {
                app: Self::app(dir),
                recovery: RecoverySync::new(lock(dir)).unwrap(),
            };
            launch.dispatch(&Default::default());
            launch
        }

        fn recover(dir: &Path) -> Self {
            let mut app = Self::app(dir);
            let recovery = RecoverySync::restore(lock(dir), &mut app).unwrap();
            let mut launch = Self { app, recovery };
            launch.dispatch(&Default::default());
            launch
        }

        fn dispatch(&mut self, outcome: &cadence_app::Outcome) -> bool {
            apply_outcome_with_hooks(&mut self.app, None, outcome, &mut self.recovery).unwrap()
        }

        fn act(&mut self, action: Action) {
            let outcome = self.app.apply(action).unwrap();
            self.dispatch(&outcome);
        }

        fn set_tempo(&mut self, bpm: f64) {
            self.act(Action::SetTempo { bpm });
        }

        /// Let the autosave interval pass and give the host its next chance to write.
        fn wait_for_autosave(&mut self) {
            self.recovery.last_write = None;
            self.recovery.sync(&self.app);
        }

        fn save(&mut self) {
            let path = self.app.document().save_path().clone();
            self.act(Action::Save {
                to: Destination::unused(path),
            });
            assert!(!self.app.dirty());
        }

        fn quit(mut self) {
            let outcome = self.app.request_quit();
            assert!(self.dispatch(&outcome), "unsaved work held the editor open");
            self.recovery.finish(&self.app);
        }

        fn answer_quit(&mut self, key: &str) {
            assert!(!self.app.request_quit().quit);
            let outcomes = self.app.press_keys([key]).unwrap();
            assert!(outcomes.iter().any(|outcome| self.dispatch(outcome)));
        }

        fn discard_and_quit(mut self) {
            self.answer_quit("y");
            self.recovery.finish(&self.app);
        }
    }

    fn session(dir: &Path) -> SessionDir {
        SessionDir::at(dir.join("session"))
    }

    fn lock(dir: &Path) -> InstanceLock {
        session(dir).acquire_lock().unwrap()
    }

    /// The tempo stored in each snapshot on disk, slowest first.
    fn snapshots(dir: &Path) -> Vec<f64> {
        let paths = session(dir).recovery_paths().unwrap();
        let mut tempos: Vec<f64> = paths
            .iter()
            .map(|path| load_document(path).unwrap().0.bpm.as_f64())
            .collect();
        tempos.sort_by(f64::total_cmp);
        tempos
    }

    fn newest_snapshot(dir: &Path) -> (Project, LiveFlags) {
        let paths = session(dir).recovery_paths().unwrap();
        load_document(paths.last().unwrap()).unwrap()
    }

    fn crash_with_unsaved_tempo(dir: &Path, bpm: f64) {
        Launch::normal(dir).set_tempo(bpm);
    }

    /// Mutes stay outside undo, so the song still differs from the saved one after an undo.
    fn crash_with_a_muted_lane(dir: &Path, bpm: f64) {
        let mut launch = Launch::normal(dir);
        let lane = launch.app.project().lanes[0].id;
        launch.act(Action::SetLaneMuted { lane, muted: true });
        launch.set_tempo(bpm);
        launch.wait_for_autosave();
    }

    #[test]
    fn unsaved_work_returns_after_a_normal_launch_and_quit() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        Launch::normal(dir.path()).quit();

        let recovered = Launch::recover(dir.path());
        assert_eq!(recovered.app.project().bpm.as_f64(), 151.0);
        assert!(recovered.app.dirty());
    }

    #[test]
    fn repeated_crashes_keep_every_session_and_restore_the_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 163.0);
        crash_with_unsaved_tempo(dir.path(), 151.0);
        assert_eq!(snapshots(dir.path()), [151.0, 163.0]);

        let mut newest = Launch::recover(dir.path());
        assert_eq!(newest.app.project().bpm.as_f64(), 151.0);
        newest.save();
        newest.quit();
        assert_eq!(snapshots(dir.path()), [163.0]);

        let earlier = Launch::recover(dir.path());
        assert_eq!(earlier.app.project().bpm.as_f64(), 163.0);
        earlier.discard_and_quit();
        assert!(snapshots(dir.path()).is_empty());
    }

    #[test]
    fn saving_ends_only_the_running_sessions_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        let mut launch = Launch::normal(dir.path());
        launch.set_tempo(163.0);
        assert_eq!(snapshots(dir.path()), [151.0, 163.0]);
        launch.save();
        assert_eq!(snapshots(dir.path()), [151.0]);
        launch.quit();
        assert_eq!(snapshots(dir.path()), [151.0]);
    }

    #[test]
    fn discarding_ends_only_the_running_sessions_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        let mut launch = Launch::normal(dir.path());
        launch.set_tempo(163.0);
        assert_eq!(snapshots(dir.path()), [151.0, 163.0]);
        launch.discard_and_quit();
        assert_eq!(snapshots(dir.path()), [151.0]);
    }

    #[test]
    fn a_crash_after_recovery_keeps_the_recovered_work_and_later_edits() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        drop(Launch::recover(dir.path()));
        assert_eq!(snapshots(dir.path()), [151.0]);

        // Enough edits to push the recovery itself out of the undo history.
        let mut launch = Launch::recover(dir.path());
        for step in 1..=150 {
            launch.set_tempo(100.0 + f64::from(step));
        }
        launch.wait_for_autosave();
        assert_eq!(snapshots(dir.path()), [250.0]);
    }

    #[test]
    fn undoing_a_recovery_keeps_it_for_the_next_launch() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        let mut launch = Launch::recover(dir.path());
        launch.act(Action::Undo);
        assert!(!launch.app.dirty());
        assert_eq!(snapshots(dir.path()), [151.0]);
        launch.quit();
        assert_eq!(snapshots(dir.path()), [151.0]);

        let mut launch = Launch::recover(dir.path());
        launch.act(Action::Undo);
        launch.act(Action::Redo);
        launch.wait_for_autosave();
        assert_eq!(launch.app.project().bpm.as_f64(), 151.0);
        assert_eq!(snapshots(dir.path()), [151.0]);
        launch.save();
        assert!(snapshots(dir.path()).is_empty());
    }

    #[test]
    fn work_that_follows_an_undone_recovery_is_kept_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        let mut launch = Launch::recover(dir.path());
        launch.act(Action::Undo);
        launch.set_tempo(163.0);
        launch.wait_for_autosave();
        assert_eq!(snapshots(dir.path()), [151.0, 163.0]);
        launch.act(Action::Undo);
        assert_eq!(snapshots(dir.path()), [151.0]);

        launch.act(Action::Redo);
        launch.wait_for_autosave();
        assert_eq!(snapshots(dir.path()), [151.0, 163.0]);
        launch.save();
        assert_eq!(snapshots(dir.path()), [151.0]);
    }

    #[test]
    fn undoing_a_recovery_and_the_edits_after_it_keeps_what_was_recovered() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        let mut launch = Launch::recover(dir.path());
        launch.set_tempo(163.0);
        launch.wait_for_autosave();
        assert_eq!(snapshots(dir.path()), [163.0]);
        launch.act(Action::Undo);
        launch.act(Action::Undo);
        launch.quit();
        assert_eq!(snapshots(dir.path()), [151.0]);

        // Setting the saved tempo by hand leaves nothing unsaved either.
        let mut launch = Launch::recover(dir.path());
        let saved = Launch::app(dir.path()).project().bpm.as_f64();
        launch.set_tempo(163.0);
        launch.wait_for_autosave();
        launch.set_tempo(saved);
        launch.quit();
        assert_eq!(snapshots(dir.path()), [151.0]);
    }

    #[test]
    fn a_recovery_ends_once_the_saved_song_holds_all_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::normal(dir.path());
        let lane = launch.app.project().lanes[0].id;
        launch.act(Action::SetLaneMuted { lane, muted: true });
        launch.wait_for_autosave();
        drop(launch);
        let mut launch = Launch::recover(dir.path());
        launch.act(Action::Undo);
        assert_eq!(snapshots(dir.path()).len(), 1);
        launch.save();
        assert!(snapshots(dir.path()).is_empty());
        drop(launch);

        crash_with_unsaved_tempo(dir.path(), 151.0);
        let mut launch = Launch::normal(dir.path());
        launch.set_tempo(151.0);
        launch.save();
        assert_eq!(snapshots(dir.path()), [151.0]);
        let Launch { mut app, recovery } = launch;
        drop(recovery);
        let recovery = RecoverySync::restore(lock(dir.path()), &mut app).unwrap();
        assert!(app.status().contains("already has"), "{}", app.status());
        Launch { app, recovery }.quit();
        assert!(snapshots(dir.path()).is_empty());
    }

    #[test]
    fn leaving_an_undone_recovery_keeps_its_work_whatever_becomes_of_the_song() {
        let kept_after = |leave: fn(&mut Launch)| {
            let dir = tempfile::tempdir().unwrap();
            crash_with_a_muted_lane(dir.path(), 151.0);
            let mut launch = Launch::recover(dir.path());
            launch.act(Action::Undo);
            launch.wait_for_autosave();
            leave(&mut launch);
            launch.recovery.finish(&launch.app);
            snapshots(dir.path())
        };
        let save_and_quit = kept_after(|launch| launch.answer_quit("s"));
        assert_eq!(save_and_quit, [151.0]);
        let discard_and_quit = kept_after(|launch| launch.answer_quit("y"));
        assert_eq!(discard_and_quit, [151.0]);
        let save_then_new = kept_after(|launch| {
            launch.save();
            launch.act(Action::New { title: None });
            assert!(launch.app.document().is_untitled());
        });
        assert_eq!(save_then_new, [151.0]);
    }

    #[test]
    fn undoing_a_recovery_that_muted_a_lane_keeps_the_recovered_notes() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_a_muted_lane(dir.path(), 151.0);
        assert_eq!(snapshots(dir.path()), [151.0]);

        let mut launch = Launch::recover(dir.path());
        launch.act(Action::Undo);
        assert!(launch.app.dirty());
        launch.wait_for_autosave();
        assert!(snapshots(dir.path()).contains(&151.0));

        launch.act(Action::Redo);
        launch.wait_for_autosave();
        assert_eq!(snapshots(dir.path()), [151.0]);
    }

    #[test]
    fn opening_another_song_ends_the_recovered_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        crash_with_unsaved_tempo(dir.path(), 151.0);

        let mut launch = Launch::recover(dir.path());
        launch.act(Action::New { title: None });
        assert_eq!(snapshots(dir.path()), [151.0]);
        let discard = launch.app.press_keys(["y"]).unwrap();
        discard.iter().for_each(|outcome| {
            launch.dispatch(outcome);
        });
        assert!(launch.app.document().is_untitled());
        assert!(snapshots(dir.path()).is_empty());
        launch.set_tempo(163.0);
        launch.wait_for_autosave();
        assert_eq!(snapshots(dir.path()), [163.0]);
    }

    #[test]
    fn undoing_this_sessions_own_edits_leaves_nothing_to_recover() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::normal(dir.path());
        launch.set_tempo(163.0);
        assert_eq!(snapshots(dir.path()), [163.0]);
        launch.act(Action::Undo);
        assert!(snapshots(dir.path()).is_empty());
    }

    #[test]
    fn a_sound_being_tried_out_never_reaches_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::normal(dir.path());
        let grooves = [3, 4].map(FilterEnvPreset::neutral).to_vec();
        launch
            .app
            .set_filter_grooves(FilterGrooveCatalog::from_grooves(grooves).unwrap());
        launch.act(Action::AddEffect {
            rack: RackRef::Master,
            kind: "filter".into(),
        });
        let filter = launch.app.project().master.chain.last().unwrap().id;
        let lead = RackRef::Rack(launch.app.project().lanes[0].rack);

        let browsers: [&dyn Fn(&mut App); 2] = [
            &|app| {
                app.open_rack(lead).unwrap();
                app.open_preset_browser_view().unwrap();
            },
            &|app| {
                app.open_effect(filter).unwrap();
                app.open_groove_browser_view(filter).unwrap();
            },
        ];
        let [presets, grooves] = browsers;
        let cases = [
            (presets, 151.0, true),
            (presets, 153.0, false),
            (grooves, 155.0, true),
            (grooves, 157.0, false),
        ];
        for (open_browser, bpm, first_snapshot) in cases {
            if first_snapshot {
                launch.save();
            }
            launch.set_tempo(bpm);
            assert_eq!(snapshots(dir.path()).is_empty(), first_snapshot);
            let authored = launch.app.project().clone();
            open_browser(&mut launch.app);
            launch.app.press_keys(["Down", "Down", "Down"]).unwrap();
            assert!(
                launch.app.project() != &authored,
                "nothing is being tried out"
            );
            launch.wait_for_autosave();
            assert!(newest_snapshot(dir.path()).0 == authored, "at {bpm} BPM");

            launch.app.press_keys(["Esc"]).unwrap();
            assert!(launch.app.project() == &authored);
        }
    }

    #[test]
    fn mutes_and_solos_changed_after_the_last_edit_reach_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::normal(dir.path());
        launch.set_tempo(151.0);
        let [first, second] = [0, 1].map(|lane| launch.app.project().lanes[lane].id);
        for change in [
            Action::SetLaneMuted {
                lane: first,
                muted: true,
            },
            Action::SetLaneSolo {
                lane: second,
                solo: true,
            },
            Action::SetLaneMuted {
                lane: first,
                muted: false,
            },
        ] {
            launch.act(change);
            launch.wait_for_autosave();
            assert_eq!(&newest_snapshot(dir.path()).1, launch.app.flags());
        }
    }
}
