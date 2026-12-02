//! Cohesive error-accumulating host session controller (`HostSession`) and real
//! OS hardware I/O adapter (`HostOsIo`) unifying GUI, `--stdio`, `--script`, `--ctl`,
//! and MCP host lifecycles.

use super::bridge::EngineRuntimeState;
use super::ctl::CtlServer;
use super::RecoverySync;
use anyhow::Result;
use cadence_app::{
    App, CoreHostIo, GraphBundleReport, HostIo, SampleCatalogEntry, SubgraphPresetEntry,
    TakeCatalogEntry,
};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{NodeId, Project};
use cadence_core::runtime::AudioInventory;
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::store::{DirEntryInfo, InstanceLock, SessionDir};
use cadence_engine::audio::AudioRuntime;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// OS-backed [`HostIo`] adapter extending [`CoreHostIo`] with live CPAL audio device
/// inventory and hardware MIDI input/output port enumeration.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostOsIo;

impl HostIo for HostOsIo {
    fn current_dir(&self) -> Result<PathBuf> {
        CoreHostIo.current_dir()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        CoreHostIo.home_dir()
    }
    fn exists(&self, path: &Path) -> bool {
        CoreHostIo.exists(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        CoreHostIo.is_dir(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        CoreHostIo.is_file(path)
    }
    fn file_len(&self, path: &Path) -> Result<u64> {
        CoreHostIo.file_len(path)
    }
    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        CoreHostIo.canonicalize(path)
    }
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        CoreHostIo.read_dir(path)
    }
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        CoreHostIo.read_bounded(path, max_bytes)
    }
    fn write_atomic(&self, path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
        CoreHostIo.write_atomic(path, max_bytes, payload)
    }
    fn create_dir_all(&self, path: &Path) -> Result<()> {
        CoreHostIo.create_dir_all(path)
    }
    fn remove_file(&self, path: &Path) -> Result<()> {
        CoreHostIo.remove_file(path)
    }
    fn config_path(&self) -> PathBuf {
        CoreHostIo.config_path()
    }
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        CoreHostIo.save_user_config(config)
    }
    fn audio_inventory(&self) -> AudioInventory {
        AudioRuntime::enumerate_system_inventory()
    }
    fn midi_input_ports(&self) -> Vec<String> {
        #[cfg(feature = "midi")]
        {
            cadence_engine::midi::list_ports().unwrap_or_default()
        }
        #[cfg(not(feature = "midi"))]
        {
            Vec::new()
        }
    }
    fn midi_output_ports(&self) -> Vec<String> {
        #[cfg(feature = "midi")]
        {
            cadence_engine::midi::list_output_ports().unwrap_or_default()
        }
        #[cfg(not(feature = "midi"))]
        {
            Vec::new()
        }
    }
    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        CoreHostIo.discover_samples(extra_dirs, project_path, config)
    }
    fn discover_sample_entries(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<SampleCatalogEntry> {
        CoreHostIo.discover_sample_entries(extra_dirs, project_path, config)
    }
    fn discover_subgraph_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<SubgraphPresetEntry> {
        CoreHostIo.discover_subgraph_presets(extra_dirs, project_path, config)
    }
    fn discover_filter_grooves(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> FilterGrooveCatalog {
        CoreHostIo.discover_filter_grooves(extra_dirs, project_path, config)
    }
    fn discover_takes(&self, project_path: Option<&Path>) -> Vec<TakeCatalogEntry> {
        CoreHostIo.discover_takes(project_path)
    }
    fn load_take(&self, path: &Path) -> Result<cadence_core::take::Take> {
        CoreHostIo.load_take(path)
    }
    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        CoreHostIo.load_sample_file(path, label)
    }
    fn load_project_or_bundle(&self, path: &Path) -> Result<(Project, PathBuf)> {
        CoreHostIo.load_project_or_bundle(path)
    }
    fn bundle_project(
        &self,
        project: &Project,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved_samplers: &BTreeMap<NodeId, PathBuf>,
        target_dir: &Path,
    ) -> Result<(Project, GraphBundleReport)> {
        CoreHostIo.bundle_project(project, asset_base, library, resolved_samplers, target_dir)
    }
    fn save_portable_bundle(
        &self,
        project: &Project,
        library: &SampleLibrary,
        target_dir: &Path,
    ) -> Result<GraphBundleReport> {
        CoreHostIo.save_portable_bundle(project, library, target_dir)
    }
    fn import_external(&self, path: &Path) -> Result<Project> {
        CoreHostIo.import_external(path)
    }
    fn import_external_with_context(
        &self,
        path: &Path,
        extra_dirs: &[PathBuf],
        config: &UserConfig,
    ) -> Result<(Project, Option<String>)> {
        CoreHostIo.import_external_with_context(path, extra_dirs, config)
    }
}

/// Cohesive error-accumulating host session controller unifying GUI, `--stdio`,
/// `--script`, `--ctl`, and MCP lifecycles.
///
/// Guarantees that teardown (`shutdown`) never skips `stop_audition`, `live_notes_off`,
/// take sealing, forced crash-recovery flush, or `--ctl` socket cleanup when an
/// earlier operation failed.
pub struct HostSession {
    pub runtime_state: EngineRuntimeState,
    pub recovery: RecoverySync,
    pub ctl: Option<CtlServer>,
    lock: Option<InstanceLock>,
    errors: Vec<anyhow::Error>,
    shut_down: bool,
}

impl HostSession {
    pub fn new(
        session_dir: Option<SessionDir>,
        filter_grooves: FilterGrooveCatalog,
        lock: Option<InstanceLock>,
        ctl: Option<CtlServer>,
    ) -> Self {
        Self {
            runtime_state: EngineRuntimeState::with_session_and_grooves(
                session_dir.clone(),
                filter_grooves,
            ),
            recovery: RecoverySync::new(session_dir),
            ctl,
            lock,
            errors: Vec::new(),
            shut_down: false,
        }
    }

    pub fn headless(filter_grooves: FilterGrooveCatalog) -> Self {
        Self::new(None, filter_grooves, None, None)
    }

    /// Record a non-fatal lifecycle error without aborting subsequent cleanup.
    pub fn record_error(&mut self, err: anyhow::Error) {
        self.errors.push(err);
    }

    /// Record an error from `res`, returning `Some(T)` on success.
    pub fn record_result<T>(&mut self, res: Result<T>) -> Option<T> {
        match res {
            Ok(v) => Some(v),
            Err(err) => {
                self.errors.push(err);
                None
            }
        }
    }

    /// Start explicit `--record-take <path>` recording on the session runtime.
    pub fn start_take(&mut self, path: PathBuf, app: &App) -> Result<()> {
        self.runtime_state
            .take_recorder
            .start_explicit_path(path, app)
    }

    /// Perform throttled crash-recovery sync during live editing.
    #[inline]
    pub fn sync_recovery(&mut self, app: &App) {
        self.recovery.sync(app);
    }

    /// Error-accumulating deterministic host teardown:
    /// 1. Stops active audition & releases all sustained live notes on `audio`.
    /// 2. Cancels any in-progress audio input capture and silences the audio engine.
    /// 3. Seals active `.take.jsonl` journals.
    /// 4. Forces atomic crash-recovery flush (writing dirty state or clearing clean state).
    /// 5. Tears down `--ctl` Unix socket and releases the session instance lock.
    pub fn shutdown(&mut self, app: &mut App, audio: Option<&mut AudioRuntime>) -> Result<()> {
        if self.shut_down {
            return self.drain_errors();
        }
        self.shut_down = true;

        // 1. Always stop audition and release all held live notes regardless of earlier errors.
        let _ = app.release_all_jam_notes();
        if app.audition().is_active() {
            app.clear_audition_from_host();
        }
        if let Some(engine) = audio {
            engine.stop_audition();
            if let Some(plan) = self.runtime_state.cached_plan() {
                for vg in &plan.voice_groups {
                    for midi in 0..=127 {
                        engine.live_note_off_instrument(vg.inst_id, midi);
                    }
                }
            }
            self.runtime_state.recorder.cancel(engine);
            engine.panic_silence();
        }

        // 2. Always seal take journals.
        if let Err(err) = self
            .runtime_state
            .take_recorder
            .seal_all(app.transport().step)
        {
            self.errors.push(err);
        }

        // 3. Always force recovery flush on exit (writes dirty project, clears clean project).
        if let Err(err) = self.recovery.flush_on_exit(app) {
            self.errors.push(err);
        }

        // 4. Close control socket and release instance lock cleanly.
        drop(self.ctl.take());
        drop(self.lock.take());

        self.drain_errors()
    }

    fn drain_errors(&mut self) -> Result<()> {
        if self.errors.is_empty() {
            return Ok(());
        }
        let mut iter = self.errors.drain(..);
        let first = iter.next().expect("non-empty error list");
        let extra: Vec<String> = iter.map(|e| format!("{e:#}")).collect();
        if extra.is_empty() {
            Err(first)
        } else {
            Err(first.context(format!(
                "Additional host shutdown errors: {}",
                extra.join("; ")
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{default_demo_project, start_audio};
    use cadence_app::{Action, AuditionCommand, MemoryHostIo};
    use cadence_core::config::UserConfig;

    #[test]
    fn host_session_shutdown_flushes_dirty_recovery_and_stops_audition_despite_earlier_errors() {
        let dir = tempfile::tempdir().unwrap();
        let session_dir = SessionDir::at(dir.path().join("sess"));
        let lock = session_dir.acquire_lock().unwrap();
        let mut app = App::from_project(
            default_demo_project(&UserConfig::default()),
            Arc::new(MemoryHostIo::default()),
        );
        let (mut engine, _) = start_audio(&app, true).unwrap();

        let mut session = HostSession::new(
            Some(session_dir.clone()),
            FilterGrooveCatalog::empty(),
            Some(lock),
            None,
        );
        // Simulate an earlier host error + dirty edit + active audition.
        session.record_error(anyhow::anyhow!("simulated earlier audio failure"));
        app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
        assert!(app.dirty());
        let _ = app.start_audition(AuditionCommand::TestTone);
        assert!(app.audition().is_active());

        let err = session
            .shutdown(&mut app, Some(&mut engine))
            .expect_err("accumulated earlier error must be surfaced");
        assert!(err.to_string().contains("simulated earlier audio failure"));
        assert!(
            !app.audition().is_active(),
            "shutdown must clear active audition even after an earlier error"
        );
        let recovered = session_dir
            .load_recovery()
            .unwrap()
            .expect("forced exit recovery flush must persist dirty edits immediately");
        assert_eq!(recovered.meta.bpm, 142.0);
        engine.shutdown();
    }
}
