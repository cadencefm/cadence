//! Crash recovery owns the session file, write cadence and successful publication.
use anyhow::{Context, Result};
use cadence_app::{App, DurableDocument, PersistenceStamp};
use cadence_core::store::SessionDir;
use cadence_formats::project::{load_session_recovery, write_session_recovery};
use std::time::{Duration, Instant};

const WRITE_INTERVAL: Duration = Duration::from_secs(2);

enum Slot {
    Empty,
    Unopened,
    Owned,
    Discarded,
}

struct Checkpoint {
    session: SessionDir,
    slot: Slot,
    synced: Option<PersistenceStamp>,
    next_attempt: Option<Instant>,
}

/// The editor polls while idle so a change inside the write interval cannot
/// remain pending indefinitely just because the user stopped typing.
pub struct RecoverySync(Option<Checkpoint>);

impl RecoverySync {
    pub fn new(session: Option<SessionDir>) -> Self {
        Self(session.map(|session| Checkpoint {
            slot: if session.has_recovery() {
                Slot::Unopened
            } else {
                Slot::Empty
            },
            session,
            synced: None,
            next_attempt: None,
        }))
    }

    pub fn restore(&mut self, app: &mut App) -> Result<()> {
        let checkpoint = self.0.as_mut().context("No session directory")?;
        let (project, flags) = load_session_recovery(&checkpoint.session)?
            .context("No crash-recovery snapshot found for this project")?;
        app.session(cadence_app::SessionOp::Recover {
            checkpoint: checkpoint.session.recovery_path(),
            project: Box::new(project),
            flags,
        })?;
        checkpoint.slot = Slot::Owned;
        checkpoint.synced = None;
        Ok(())
    }

    pub fn sync(&mut self, document: DurableDocument<'_>) -> Result<()> {
        self.update(document, Some(Instant::now()))
    }

    pub(super) fn poll(&mut self, app: &mut App) -> bool {
        if let Err(error) = self.sync(app.durable_document()) {
            app.set_status(format!("Recovery failed: {error:#}"));
            return true;
        }
        false
    }

    pub fn flush_on_exit(&mut self, document: DurableDocument<'_>) -> Result<()> {
        self.update(document, None)
    }

    pub fn discard(&mut self) -> Result<()> {
        if let Some(checkpoint) = &mut self.0 {
            if matches!(checkpoint.slot, Slot::Owned) {
                checkpoint.session.clear_recovery()?;
            }
            checkpoint.slot = Slot::Discarded;
        }
        Ok(())
    }

    fn update(&mut self, document: DurableDocument<'_>, now: Option<Instant>) -> Result<()> {
        let Some(checkpoint) = &mut self.0 else {
            return Ok(());
        };
        if matches!(checkpoint.slot, Slot::Discarded) {
            return Ok(());
        }
        let stamp = document.stamp();
        if checkpoint.synced.as_ref() == Some(&stamp) {
            return Ok(());
        }
        let session = &checkpoint.session;
        if document.dirty() {
            if let Some(now) = now {
                if checkpoint
                    .next_attempt
                    .is_some_and(|deadline| now < deadline)
                {
                    return Ok(());
                }
                checkpoint.next_attempt = Some(now + WRITE_INTERVAL);
            }
            let project = document.recovery_project(&session.recovery_path())?;
            if matches!(checkpoint.slot, Slot::Unopened) {
                // Never overwrite a recovery file the user declined to open.
                let path = session.preserve_recovery()?;
                eprintln!(
                    "Cadence preserved the previous recovery file at {}",
                    path.display()
                );
                checkpoint.slot = Slot::Empty;
            }
            write_session_recovery(session, &project, document.flags())?;
            checkpoint.slot = Slot::Owned;
        } else if matches!(checkpoint.slot, Slot::Owned) {
            session.clear_recovery()?;
            checkpoint.slot = Slot::Empty;
            checkpoint.next_attempt = None;
        }
        checkpoint.synced = Some(stamp);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::FormatsHostIo;
    use cadence_app::{DocumentPath, Project, SoundRackRef};
    use cadence_core::mixer::{LiveFlags, Rack};
    use cadence_core::rack::RackPatch;
    use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata};
    use std::fs;
    use std::path::Path;

    fn app_at(project: Project, path: &Path) -> App {
        App::with_host_io(
            project,
            LiveFlags::default(),
            DocumentPath::Opened(path.to_owned()),
            SampleLibrary::from_roots_only(&[], Some(path)),
            FormatsHostIo::default_os(),
        )
        .unwrap()
    }

    fn mute(app: &mut App, index: usize) {
        let lane = app.document().project().lanes[index].id;
        app.live(cadence_app::LiveOp::set_lane_muted(lane, true))
            .unwrap();
    }

    #[test]
    fn recovery_matches_save_during_a_trial_and_picks_up_later_live_flags() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().to_owned());
        let mut recovery = RecoverySync::new(Some(session.clone()));
        let original = Project::demo();
        let path = dir.path().join("saved.json");
        let mut app = app_at(original.clone(), &path);
        app.studio(cadence_app::StudioCommand::OpenRack(SoundRackRef::Rack(
            original.lanes[0].rack,
        )))
        .unwrap();
        app.studio(cadence_app::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        if app.document().project() == &original {
            app.press_key("Down").unwrap();
        }
        assert_ne!(app.document().project(), &original);
        assert!(!app.document().dirty());
        mute(&mut app, 0);
        let start = Instant::now();
        recovery
            .update(app.durable_document(), Some(start))
            .unwrap();
        app.session(cadence_app::SessionOp::WriteProjectCopy(path.clone()))
            .unwrap();
        let saved = cadence_formats::project::load_document(&path).unwrap();
        assert_eq!(saved.0, original);
        assert_eq!(load_session_recovery(&session).unwrap().unwrap(), saved);
        assert_ne!(app.document().project(), &original);
        app.press_key("Esc").unwrap();
        mute(&mut app, 1);
        assert_eq!(app.document().revision(), 0);
        recovery
            .update(app.durable_document(), Some(start))
            .unwrap();
        assert_eq!(load_session_recovery(&session).unwrap().unwrap(), saved);
        recovery
            .update(app.durable_document(), Some(start + WRITE_INTERVAL))
            .unwrap();
        let (project, flags) = load_session_recovery(&session).unwrap().unwrap();
        assert_eq!(project, original);
        assert_eq!(&flags, app.document().flags());
        assert_eq!(flags.muted_lanes.len(), 2);
        app.session(cadence_app::SessionOp::Save { path }).unwrap();
        recovery.sync(app.durable_document()).unwrap();
        assert!(!session.has_recovery());
    }

    #[test]
    fn failed_write_retries_and_exit_flushes_the_latest_document() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().join("session"));
        let mut recovery = RecoverySync::new(Some(session.clone()));
        let mut app = app_at(Project::demo(), &dir.path().join("one.json"));
        mute(&mut app, 0);
        fs::write(session.root(), b"occupied").unwrap();
        let start = Instant::now();
        assert!(recovery
            .update(app.durable_document(), Some(start))
            .is_err());
        assert!(app.document().dirty());
        fs::remove_file(session.root()).unwrap();
        recovery
            .update(app.durable_document(), Some(start + WRITE_INTERVAL))
            .unwrap();
        assert_eq!(
            &load_session_recovery(&session).unwrap().unwrap().1,
            app.document().flags()
        );
        app.session(cadence_app::SessionOp::New {
            title: Some("Another song".into()),
        })
        .unwrap();
        recovery.flush_on_exit(app.durable_document()).unwrap();
        let (new_song, _) = load_session_recovery(&session).unwrap().unwrap();
        assert_eq!(new_song.title.as_str(), "Another song");
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        recovery.flush_on_exit(app.durable_document()).unwrap();
        let (restored, flags) = load_session_recovery(&session).unwrap().unwrap();
        assert_eq!(&restored, app.document().project());
        assert_eq!(&flags, app.document().flags());
        recovery.discard().unwrap();
        recovery.flush_on_exit(app.durable_document()).unwrap();
        assert!(!session.has_recovery());
    }

    #[test]
    fn unopened_recovery_survives_a_clean_exit_and_a_different_song() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().to_owned());
        let prior = Project::empty();
        write_session_recovery(&session, &prior, &LiveFlags::default()).unwrap();
        let mut app = app_at(Project::demo(), &dir.path().join("demo.json"));
        let mut recovery = RecoverySync::new(Some(session.clone()));
        recovery.sync(app.durable_document()).unwrap();
        recovery.flush_on_exit(app.durable_document()).unwrap();
        assert_eq!(load_session_recovery(&session).unwrap().unwrap().0, prior);
        mute(&mut app, 0);
        recovery.sync(app.durable_document()).unwrap();
        assert_eq!(
            &load_session_recovery(&session).unwrap().unwrap().0,
            app.document().project()
        );
        recovery.discard().unwrap();
        let retained = fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            cadence_formats::project::load_project(&retained).unwrap(),
            prior
        );
    }

    #[test]
    fn recovery_reopens_original_sample_across_directories_and_a_preset_trial() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().join("session"));
        let mut recovery = RecoverySync::new(Some(session.clone()));
        let source = dir.path().join("song");
        let other = dir.path().join("other");
        for (base, amplitude) in [(&source, 0.4), (&other, 0.1)] {
            fs::create_dir(base).unwrap();
            write_wav_with_metadata(
                &base.join("pulse.wav"),
                &[amplitude; 128],
                None,
                8000,
                &SampleMetadata::default(),
            )
            .unwrap();
        }
        let mut project = Project::demo();
        let rack_id = project.lanes[0].rack;
        let mut patch = RackPatch::default_sampler();
        patch.sampler_modules_mut().next().unwrap().2.path = Some("./pulse.wav".into());
        *project.rack_mut(rack_id).unwrap() = Rack::voice(rack_id, "Original", patch);
        let mut original = app_at(project, &source.join("source.json"));
        let expected = source.join("pulse.wav").canonicalize().unwrap();
        original
            .studio(cadence_app::StudioCommand::OpenRack(SoundRackRef::Rack(
                rack_id,
            )))
            .unwrap();
        original
            .studio(cadence_app::StudioCommand::BrowsePresets(
                original
                    .editor()
                    .workspace()
                    .active_voice_rack(original.document().project()),
            ))
            .unwrap();
        if !original.durable_document().preview_active() {
            original.press_key("Down").unwrap();
        }
        assert!(original.durable_document().preview_active());
        mute(&mut original, 1);
        let document = original.durable_document();
        assert!(document
            .sample_bank()
            .iter()
            .any(|(_, sample)| sample.resolved_path == expected));
        recovery.sync(document).unwrap();
        let mut reopened = app_at(Project::empty(), &other.join("new.json"));
        RecoverySync::new(Some(session))
            .restore(&mut reopened)
            .unwrap();
        assert!(reopened.document().current_save_path().is_none());
        let opened: Vec<_> = reopened
            .assets()
            .resolved()
            .bank()
            .into_iter()
            .map(|(_, sample)| sample.resolved_path.clone())
            .collect();
        assert_eq!(
            opened,
            [expected],
            "unresolved media: {:?}",
            reopened.assets().resolved().issues()
        );
        assert_eq!(reopened.document().flags(), original.document().flags());
    }
}
