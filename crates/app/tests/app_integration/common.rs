#![allow(dead_code)]

use anyhow::Result;
use cadence_app::host_io::{DirEntryInfo, FileMetadataSummary, HostIo};
use cadence_app::view::FrameView;
use cadence_app::App;
use cadence_app::FileLookup;
use cadence_core::assets::PortableBundle;
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
use cadence_core::material::Project;
use cadence_core::midi_map::MidiProfile;
use cadence_core::mixer::LiveFlags;
use cadence_core::presets::{PresetCatalog, RackPreset};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::{write_wav_with_metadata, SampleData, SampleLibrary, SampleMetadata};
use cadence_core::store::{self, BundleReport};
use cadence_core::take::{Take, TakeJournalSink};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// OS + `cadence-formats` [`HostIo`] for disk-backed `cadence-app` integration tests.
pub struct TestOsHostIo;

pub fn test_os_host_io() -> Arc<dyn HostIo> {
    Arc::new(TestOsHostIo)
}

impl FileLookup for TestOsHostIo {
    fn current_dir(&self) -> Result<PathBuf> {
        Ok(std::env::current_dir()?)
    }
    fn home_dir(&self) -> Option<PathBuf> {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    }
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn is_symlink(&self, path: &Path) -> bool {
        store::is_symlink(path)
    }
    fn is_case_insensitive_fs(&self, path: &Path) -> bool {
        store::is_case_insensitive_path(path)
    }
    fn file_len(&self, path: &Path) -> Result<u64> {
        Ok(std::fs::metadata(path)?.len())
    }
    fn file_identity(&self, path: &Path) -> Result<store::FileIdentity> {
        store::file_identity(path)
    }
    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        Ok(std::fs::canonicalize(path)?)
    }
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let p = entry.path();
            let ft = entry.file_type()?;
            out.push(DirEntryInfo {
                file_name: entry.file_name().to_string_lossy().into_owned(),
                is_dir: ft.is_dir() || (ft.is_symlink() && p.is_dir()),
                is_file: ft.is_file() || (ft.is_symlink() && p.is_file()),
                path: p,
            });
        }
        Ok(out)
    }
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        store::read_bounded(path, max_bytes)
    }
    fn load_take(&self, path: &Path, recover: bool) -> Result<Take> {
        if recover {
            cadence_formats::take::load_take_recover(path)
        } else {
            cadence_formats::take::load_take(path)
        }
    }
    fn peek_file_summary(&self, path: &Path) -> Option<FileMetadataSummary> {
        let bytes = store::read_bounded(path, store::MAX_PROJECT_BYTES).ok()?;
        Some(cadence_formats::preview::peek_json_summary(&bytes))
    }
}

impl HostIo for TestOsHostIo {
    fn write_atomic(
        &self,
        path: &Path,
        max_bytes: u64,
        payload: &[u8],
        mode: store::WriteMode,
    ) -> Result<()> {
        store::publish_atomic_bytes(path, max_bytes, payload, mode)
    }
    fn create_dir_all(&self, path: &Path) -> Result<()> {
        std::fs::create_dir_all(path)?;
        Ok(())
    }
    fn discard_take_journal(&self, path: &Path) -> Result<()> {
        store::discard_take_journal(path)
    }
    fn config_path(&self) -> PathBuf {
        cadence_formats::config::default_path()
    }
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        cadence_formats::config::save_user_config_default(config)
    }
    fn load_document(&self, path: &Path) -> Result<(Project, LiveFlags)> {
        cadence_formats::project::load_document(path)
    }
    fn save_document(
        &self,
        path: &Path,
        project: &Project,
        flags: &LiveFlags,
        mode: store::WriteMode,
    ) -> Result<()> {
        let mut payload = Vec::new();
        cadence_formats::project::write_document_json(&mut payload, project, flags)?;
        self.write_atomic(path, store::MAX_PROJECT_BYTES, &payload, mode)
    }
    fn load_preset(&self, path: &Path) -> Result<RackPreset> {
        cadence_formats::presets::load_preset(path)
    }
    fn save_preset(&self, path: &Path, preset: &RackPreset, mode: store::WriteMode) -> Result<()> {
        let bytes = cadence_formats::presets::write_preset_json(preset)?;
        self.write_atomic(path, cadence_core::presets::MAX_PRESET_BYTES, &bytes, mode)
    }
    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> PresetCatalog {
        cadence_formats::presets::discover_presets(extra_dirs, project_path, config)
    }
    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        cadence_formats::samples::discover_samples_with_config(extra_dirs, project_path, config)
    }
    fn load_filter_grooves(
        &self,
        bank_ref: Option<&cadence_core::filter_patterns::GrooveBankRef>,
        asset_base: &Path,
        roots: &[PathBuf],
    ) -> FilterGrooveCatalog {
        cadence_formats::filter_grooves::load_filter_grooves_for_project(
            bank_ref, asset_base, roots,
        )
    }
    fn load_filter_grooves_file(&self, path: &Path) -> Result<FilterGrooveCatalog> {
        cadence_formats::filter_grooves::load_filter_grooves_file(path)
    }
    fn save_filter_grooves_file(
        &self,
        path: &Path,
        grooves: &[FilterEnvPreset],
        mode: store::WriteMode,
    ) -> Result<FilterGrooveCatalog> {
        cadence_formats::filter_grooves::save_filter_grooves_file(path, grooves, mode)
    }
    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile> {
        cadence_formats::midi_profile::load_midi_profile(path)
    }
    fn save_midi_profile(
        &self,
        path: &Path,
        profile: &MidiProfile,
        mode: store::WriteMode,
    ) -> Result<()> {
        let bytes = cadence_formats::midi_profile::write_midi_profile_json(profile)?;
        self.write_atomic(
            path,
            cadence_core::midi_map::MAX_MIDI_PROFILE_BYTES,
            &bytes,
            mode,
        )
    }
    fn save_portable_bundle(
        &self,
        bundle: &PortableBundle,
        target_dir: &Path,
    ) -> Result<BundleReport> {
        cadence_formats::bundle::save_portable_bundle(bundle, target_dir)
    }
    fn create_take_sink(&self, takes_dir: &Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)> {
        cadence_formats::take::create_session_journal(takes_dir)
    }
    fn save_take(
        &self,
        path: &Path,
        take: &Take,
        mode: cadence_core::store::WriteMode,
    ) -> Result<()> {
        cadence_formats::take::save_take(path, take, mode)
    }
    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> Result<usize> {
        store::prune_take_journals(latest, max_keep)
    }
    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        cadence_core::sampler::load_sample_file(path, label)
    }
}

/// Workspace root directory resolved from `crates/app`.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// Pure in-memory session pre-loaded with [`Project::demo`] (zero OS filesystem I/O).
pub fn demo_app() -> App {
    App::new_in_memory(Project::demo(), PathBuf::from("demo.json")).unwrap()
}

/// Pure in-memory session pre-loaded with [`Project::empty`] (zero OS filesystem I/O).
pub fn empty_app() -> App {
    App::new_in_memory(Project::empty(), PathBuf::from("empty.json")).unwrap()
}

/// Hermetic disk-backed [`App`] isolated from host sample roots and user config.
pub fn hermetic_app(project: Project, save_path: PathBuf) -> App {
    hermetic_app_with_roots(project, save_path, &[])
}

/// Hermetic disk-backed [`App`] with explicit sample search roots (isolated from host config).
pub fn hermetic_app_with_roots(project: Project, save_path: PathBuf, roots: &[PathBuf]) -> App {
    let lib = SampleLibrary::from_roots(roots, Some(&save_path));
    App::with_host_io(
        project,
        LiveFlags::default(),
        cadence_app::DocumentPath::Opened(save_path),
        lib,
        test_os_host_io(),
    )
    .unwrap()
}

/// Project the current [`FrameView`] using a snapshot synchronized with `app`'s transport state.
pub fn snap_view(app: &App) -> FrameView {
    let snap = AudioSnapshot {
        playing: app.playback().playing(),
        absolute_step: app.playback().transport_step(),
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    app.frame_view(&snap, "Test · 48 kHz")
}

/// Hermetic [`SampleLibrary`] pointing strictly at `factory-samples/` (plus optional project assets),
/// isolated from host `./samples/`, `~/Samples`, and `~/.config/cadence/config.json`.
pub fn factory_sample_library(
    project_path: Option<&Path>,
    include_project_assets: bool,
) -> SampleLibrary {
    SampleLibrary::from_prefixed_roots(
        &[(Some("factory-samples"), repo_root().join("factory-samples"))],
        project_path,
        include_project_assets,
    )
}

/// Write a synthetic mono 16-bit PCM sine WAV fixture at `-6 dBFS` amplitude.
pub fn write_synthetic_wav(path: &Path, sample_rate: u32, frames: usize, freq_hz: f32) {
    write_sine_wav(path, 1, sample_rate, frames, freq_hz, 0.5);
}

/// Write a synthetic mono or stereo 16-bit PCM sine WAV fixture (`amp` in `0.0..=1.0`).
pub fn write_sine_wav(
    path: &Path,
    channels: u16,
    sample_rate: u32,
    frames: usize,
    freq_hz: f32,
    amp: f32,
) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let scale = amp.clamp(0.0, 1.0);
    let samples: Vec<f32> = (0..frames)
        .map(|i| (std::f32::consts::TAU * freq_hz * (i as f32 / sample_rate as f32)).sin() * scale)
        .collect();
    let right = (channels >= 2).then_some(samples.as_slice());
    write_wav_with_metadata(
        path,
        &samples,
        right,
        sample_rate,
        &SampleMetadata::default(),
    )
    .expect("write synthetic sine WAV");
}

/// Write a synthetic linearly decaying percussive 16-bit PCM WAV fixture (`amp` in `0.0..=1.0`).
pub fn write_decay_wav(
    path: &Path,
    channels: u16,
    sample_rate: u32,
    frames: usize,
    freq_hz: f32,
    amp: f32,
) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let scale = amp.clamp(0.0, 1.0);
    let denom = frames.max(1) as f32;
    let samples: Vec<f32> = (0..frames)
        .map(|i| {
            let t = i as f32 / sample_rate as f32;
            let env = (1.0 - i as f32 / denom).max(0.0);
            (t * freq_hz * std::f32::consts::TAU).sin() * env * scale
        })
        .collect();
    let right = (channels >= 2).then_some(samples.as_slice());
    write_wav_with_metadata(
        path,
        &samples,
        right,
        sample_rate,
        &SampleMetadata::default(),
    )
    .expect("write synthetic decay WAV");
}

pub(crate) fn focused_source(app: &cadence_app::App) -> cadence_app::pointer::LensSource {
    app.frame_view(&Default::default(), "test")
        .focused_lens_source()
        .expect("a projected graph, voice or sampler")
}
