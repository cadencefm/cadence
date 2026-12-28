//! Crash-recovery autosave for the running session.
use anyhow::{Context, Result};
use cadence_app::App;
use cadence_core::store::SessionDir;
use cadence_formats::project::{InterruptedWork, SessionRecovery};
use std::time::{Duration, Instant};

const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(2);

/// Throttled atomic crash-recovery autosave tied to a [`SessionDir`].
///
/// Without a session directory it writes nothing.
#[derive(Default)]
pub struct RecoverySync {
    session: Option<SessionDir>,
    own: Option<SessionRecovery>,
    last_revision: Option<u64>,
    last_write: Option<Instant>,
}

impl RecoverySync {
    /// Autosave beside any snapshots an interrupted session left behind.
    pub fn new(session: SessionDir) -> Self {
        Self {
            session: Some(session),
            ..Self::default()
        }
    }

    /// Bring the newest readable snapshot back into `app` and keep it up to date until its
    /// work is saved or discarded.
    pub fn restore(session: SessionDir, app: &mut App) -> Result<Self> {
        let (own, work) = SessionRecovery::restore(&session)?
            .context("No crash-recovery snapshot found for this song")?;
        let skipped = skipped_note(&work);
        app.restore_recovered_snapshot(work.project, work.flags)?;
        if let Some(note) = skipped {
            app.prepend_status_warning(note);
        }
        for snapshot in work.unreadable {
            eprintln!("cadence: warning: {:#}", snapshot.into_error());
        }
        Ok(Self {
            own: Some(own),
            ..Self::new(session)
        })
    }

    /// What a launch without `--recover` tells the musician about interrupted work. It
    /// offers a restore only when [`Self::restore`] would find something to bring back.
    pub fn notice(session: &SessionDir) -> Option<String> {
        let work = match SessionRecovery::newest(session) {
            Ok(work) => work?,
            Err(error) => return Some(format!("{error:#}")),
        };
        let offer = "Crash-recovery snapshot found · restart with --recover to restore";
        Some(match skipped_note(&work) {
            Some(note) => format!("{note} · {offer}"),
            None => offer.to_owned(),
        })
    }

    /// Drop this session's unsaved work after an explicit `"Discard & Quit"` and
    /// stop autosaving.
    pub fn discard(&mut self) {
        self.session = None;
        self.end_snapshot();
    }

    pub fn sync(&mut self, app: &App) {
        if !app.dirty() {
            self.end_snapshot();
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let revision = app.revision();
        if self.last_revision == Some(revision)
            || self
                .last_write
                .is_some_and(|at| at.elapsed() < AUTOSAVE_INTERVAL)
        {
            return;
        }
        let written = match &self.own {
            Some(own) => own.update(app.project(), app.flags()),
            None => SessionRecovery::start(session, app.project(), app.flags())
                .map(|own| self.own = Some(own)),
        };
        if written.is_ok() {
            self.last_revision = Some(revision);
            self.last_write = Some(Instant::now());
        }
    }

    /// End this session's snapshot unless unsaved work still depends on it.
    pub fn finish(&mut self, app: &App) {
        if !app.dirty() {
            self.end_snapshot();
        }
    }

    fn end_snapshot(&mut self) {
        self.last_revision = None;
        if let Some(own) = self.own.take() {
            own.remove();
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
    use cadence_core::material::Project;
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
        fn on_discard_recovery(&mut self) {
            self.discard();
        }
    }

    impl Launch {
        fn app(dir: &Path) -> App {
            App::new_in_memory(Project::demo(), dir.join("song.json")).unwrap()
        }

        fn normal(dir: &Path) -> Self {
            let mut launch = Self {
                app: Self::app(dir),
                recovery: RecoverySync::new(session(dir)),
            };
            launch.dispatch(&Default::default());
            launch
        }

        fn recover(dir: &Path) -> Self {
            let mut app = Self::app(dir);
            let recovery = RecoverySync::restore(session(dir), &mut app).unwrap();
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

        fn save(&mut self) {
            let path = self.app.document().save_path().clone();
            self.act(Action::Save { path });
            assert!(!self.app.dirty());
        }

        fn quit(mut self) {
            let outcome = self.app.request_quit();
            assert!(self.dispatch(&outcome), "unsaved work held the editor open");
            self.recovery.finish(&self.app);
        }

        fn discard_and_quit(mut self) {
            assert!(!self.app.request_quit().quit);
            let outcomes = self.app.press_keys(["y"]).unwrap();
            assert!(outcomes.iter().any(|outcome| self.dispatch(outcome)));
            self.recovery.finish(&self.app);
        }
    }

    fn session(dir: &Path) -> SessionDir {
        SessionDir::at(dir.join("session"))
    }

    /// The tempo stored in each snapshot on disk, slowest first.
    fn snapshots(dir: &Path) -> Vec<f64> {
        let mut tempos: Vec<f64> = std::fs::read_dir(session(dir).root())
            .unwrap()
            .map(|entry| load_document(&entry.unwrap().path()).unwrap().0)
            .map(|project| project.bpm.as_f64())
            .collect();
        tempos.sort_by(f64::total_cmp);
        tempos
    }

    fn crash_with_unsaved_tempo(dir: &Path, bpm: f64) {
        Launch::normal(dir).set_tempo(bpm);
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

        let mut app = Launch::app(dir.path());
        let mut recovery = RecoverySync::restore(session(dir.path()), &mut app).unwrap();
        app.apply(Action::SetTempo { bpm: 163.0 }).unwrap();
        recovery.sync(&app);
        assert_eq!(snapshots(dir.path()), [163.0]);
    }
}
